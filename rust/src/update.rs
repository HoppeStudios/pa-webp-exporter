use crate::settings::{atomic_json, RuntimeLock};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub root: PathBuf,
    pub channel: PathBuf,
}
#[derive(Serialize, Deserialize)]
pub struct Channel {
    pub schema_version: u32,
    pub completed: bool,
    pub version: String,
    pub executable: PathBuf,
    pub sha256: String,
}
pub fn hash(path: &Path) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(fs::read(path)?)))
}
pub fn validate(path: &Path, version: &str) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let receipt = temp.path().join("self-test.json");
    let mut child = Command::new(path)
        .args(["--self-test", "--result-file"])
        .arg(&receipt)
        .spawn()?;
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Candidate self-test failed");
            break;
        };
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Candidate self-test timed out")
        };
        std::thread::sleep(Duration::from_millis(100));
    }
    let result: Value = serde_json::from_slice(&fs::read(receipt)?)?;
    ensure!(
        result["result"] == "passed" && result["version"] == version,
        "Candidate identity/self-test differs"
    );
    Ok(())
}
pub fn apply(config: &Config, validator: &dyn Fn(&Path, &str) -> Result<()>) -> Result<Value> {
    let channel: Channel = serde_json::from_slice(&fs::read(&config.channel)?)?;
    ensure!(
        channel.schema_version == 1 && channel.completed,
        "Channel is not a completed native release"
    );
    ensure!(
        channel.executable.is_absolute()
            && channel
                .executable
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
        "Expected a local EXE release"
    );
    ensure!(
        hash(&channel.executable)? == channel.sha256,
        "Completed EXE checksum mismatch"
    );
    fs::create_dir_all(&config.root)?;
    let root = config.root.canonicalize()?;
    let folder = root.join("native");
    fs::create_dir_all(&folder)?;
    ensure!(
        folder.canonicalize()?.starts_with(&root),
        "Native installation escaped its root"
    );
    let installed = folder.join("PA WebP Exporter.exe");
    let state = root.join("native-installed-release.json");
    if installed.exists() && hash(&installed)? == channel.sha256 {
        return Ok(json!({"state":"current","version":channel.version}));
    };
    let Ok(_lock) = RuntimeLock::acquire(&root) else {
        return Ok(json!({"state":"deferred","reason":"Native exporter is open or exporting"}));
    };
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let stage_folder = root.join("native-candidates");
    fs::create_dir_all(&stage_folder)?;
    ensure!(
        stage_folder.canonicalize()?.starts_with(&root),
        "Candidate path escaped root"
    );
    let stage = stage_folder.join(format!("{id}.exe"));
    fs::copy(&channel.executable, &stage)?;
    ensure!(
        hash(&stage)? == channel.sha256,
        "Staged EXE checksum differs"
    );
    validator(&stage, &channel.version)?;
    let previous = root.join("native-previous").join(id.to_string());
    fs::create_dir_all(&previous)?;
    ensure!(
        previous.canonicalize()?.starts_with(&root),
        "Previous path escaped root"
    );
    let previous = previous.join("PA WebP Exporter.exe");
    let had_old = installed.exists();
    if had_old {
        fs::rename(&installed, &previous)?
    };
    let activation = || -> Result<()> {
        fs::rename(&stage, &installed)?;
        validator(&installed, &channel.version)?;
        atomic_json(
            &state,
            &json!({"version":channel.version,"sha256":channel.sha256,"previous":if had_old{Some(&previous)}else{None},"installed":installed}),
        )?;
        Ok(())
    };
    if let Err(error) = activation() {
        if installed.exists() {
            let failed = root.join("native-failed");
            fs::create_dir_all(&failed)?;
            ensure!(
                failed.canonicalize()?.starts_with(&root),
                "Failed path escaped root"
            );
            fs::rename(&installed, failed.join(format!("{id}.exe")))?
        };
        if had_old {
            fs::rename(&previous, &installed)?
        };
        return Err(error);
    }
    Ok(
        json!({"state":"updated","version":channel.version,"installed":installed,"previous":if had_old{Some(previous)}else{None}}),
    )
}
pub fn run(config_file: &Path) -> Result<Value> {
    let config: Config = serde_json::from_slice(
        &fs::read(config_file).context("Missing local native updater configuration")?,
    )?;
    let result = match apply(&config, &validate) {
        Ok(value) => value,
        Err(error) => json!({"state":"failed","reason":format!("{error:#}")}),
    };
    let status = config.root.join("native-update-status.json");
    let previous: Value = fs::read(&status)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let mut compare = previous.clone();
    if let Some(map) = compare.as_object_mut() {
        map.remove("observed_utc");
    }
    let mut recorded = result.clone();
    recorded["observed_utc"] = json!(chrono::Utc::now().to_rfc3339());
    if compare != result {
        let mut events = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(config.root.join("native-update-events.jsonl"))?;
        serde_json::to_writer(&mut events, &recorded)?;
        events.write_all(b"\n")?
    };
    atomic_json(&status, &recorded)?;
    ensure!(
        result["state"] != "failed",
        "{}",
        result["reason"].as_str().unwrap_or("Update failed")
    );
    Ok(recorded)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Config) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("release.exe");
        fs::write(&source, b"new exe").unwrap();
        let channel = Channel {
            schema_version: 1,
            completed: true,
            version: "1.1.0".into(),
            executable: source.clone(),
            sha256: hash(&source).unwrap(),
        };
        let channel_file = dir.path().join("channel.json");
        atomic_json(&channel_file, &channel).unwrap();
        let config = Config {
            root: dir.path().join("app"),
            channel: channel_file,
        };
        (dir, config)
    }
    #[test]
    fn active_native_app_defers() {
        let (_temp, config) = fixture();
        let _lock = RuntimeLock::acquire(&config.root).unwrap();
        assert_eq!(apply(&config, &|_, _| Ok(())).unwrap()["state"], "deferred")
    }
    #[test]
    fn activation_failure_restores_code_and_keeps_settings() {
        let (_temp, config) = fixture();
        fs::create_dir_all(config.root.join("native")).unwrap();
        let installed = config.root.join("native/PA WebP Exporter.exe");
        fs::write(&installed, b"old exe").unwrap();
        fs::write(config.root.join("settings.json"), b"private preferences").unwrap();
        let validate = |path: &Path, _: &str| {
            ensure!(
                path.parent().unwrap().file_name().unwrap() != "native",
                "Injected installed check failure"
            );
            Ok(())
        };
        assert!(apply(&config, &validate).is_err());
        assert_eq!(fs::read(&installed).unwrap(), b"old exe");
        assert_eq!(
            fs::read(config.root.join("settings.json")).unwrap(),
            b"private preferences"
        );
    }
    #[test]
    fn completed_update_and_current_check() {
        let (_temp, config) = fixture();
        assert_eq!(apply(&config, &|_, _| Ok(())).unwrap()["state"], "updated");
        assert_eq!(apply(&config, &|_, _| Ok(())).unwrap()["state"], "current");
    }
}
