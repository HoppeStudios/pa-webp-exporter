use anyhow::{Context, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
pub fn root() -> PathBuf {
    std::env::var_os("PA_WEBP_SETTINGS_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into()))
                .join("PAWebPExporter")
        })
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub instruments: Vec<String>,
    pub resources: crate::resources::Resources,
    pub account_types: std::collections::BTreeMap<i64, crate::model::AccountKind>,
    pub schema_version: u32,
    pub native_root: PathBuf,
    pub output_directory: PathBuf,
    pub processed_directory: PathBuf,
    pub instrument: String,
    pub duration: u32,
    pub width: u32,
    pub source_timezone: String,
    pub last_date: String,
    pub display: crate::model::Display,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            instruments: vec![],
            resources: Default::default(),
            account_types: Default::default(),
            schema_version: 1,
            native_root: crate::data::default_root(),
            output_directory: crate::data::documents().join("PA WebP Exports"),
            instrument: "MNQ".into(),
            processed_directory: crate::data::documents().join("NT8 Processed"),
            duration: 70,
            width: 1280,
            source_timezone: "Europe/Budapest".into(),
            last_date: String::new(),
            display: Default::default(),
        }
    }
}
impl Settings {
    pub fn load(root: &Path) -> Self {
        fs::read(root.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(|s| s.schema_version == 1)
            .unwrap_or_default()
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        atomic_json(&root.join("settings.json"), self)
    }
}
pub fn atomic_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path.parent().context("Missing destination folder")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut temp, value)?;
    temp.write_all(b"\n")?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}
pub struct RuntimeLock {
    _file: File,
}
impl RuntimeLock {
    pub fn acquire(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("native-application.lock"))?;
        file.try_lock_exclusive()
            .context("The native exporter is open or exporting")?;
        Ok(Self { _file: file })
    }
}
impl Drop for RuntimeLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self._file);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lock_is_released() {
        let dir = tempfile::tempdir().unwrap();
        let lock = RuntimeLock::acquire(dir.path()).unwrap();
        assert!(RuntimeLock::acquire(dir.path()).is_err());
        drop(lock);
        assert!(RuntimeLock::acquire(dir.path()).is_ok());
    }
    #[test]
    fn old_preferences_load() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"schema_version":1,"instrument":"FDAX","duration":45,"width":960}"#,
        )
        .unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.instrument, "FDAX");
        assert_eq!(s.duration, 45);
    }
}
