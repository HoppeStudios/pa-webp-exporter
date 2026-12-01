use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum RenderMode {
    Auto,
    Cpu,
    Gpu,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    pub cpu_percent: u8,
    pub gpu_percent: u8,
    pub renderer: RenderMode,
}
impl Default for Resources {
    fn default() -> Self {
        Self {
            cpu_percent: 60,
            gpu_percent: 60,
            renderer: RenderMode::Auto,
        }
    }
}
impl Resources {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.cpu_percent <= 100 && self.gpu_percent <= 100,
            "Resource limits must be 0–100%"
        );
        Ok(())
    }
    pub fn preset(&self) -> usize {
        match (self.cpu_percent, self.gpu_percent) {
            (25, 25) => 0,
            (60, 60) => 1,
            (100, 100) => 2,
            _ => 3,
        }
    }
}
pub fn pace(start: Instant, percent: u8, cancel: &AtomicBool) -> Result<()> {
    if percent == 0 || percent >= 100 {
        return Ok(());
    }
    let active = start.elapsed();
    let end = Instant::now() + active.mul_f64(100.0 / percent as f64 - 1.0);
    while Instant::now() < end {
        crate::data::check(cancel)?;
        std::thread::sleep(
            end.saturating_duration_since(Instant::now())
                .min(Duration::from_millis(20)),
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_custom_limits_and_cancel() {
        assert_eq!(Resources::default().preset(), 1);
        for (rate, preset) in [(25, 0), (60, 1), (100, 2), (0, 3), (37, 3)] {
            let resources = Resources {
                cpu_percent: rate,
                gpu_percent: rate,
                ..Default::default()
            };
            resources.validate().unwrap();
            assert_eq!(resources.preset(), preset);
        }
        assert!(Resources {
            cpu_percent: 101,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(CpuLimit::apply(0).is_err());
        let start = Instant::now() - Duration::from_millis(100);
        assert!(pace(start, 1, &AtomicBool::new(true)).is_err());
    }
}
// Windows Job CPU rate control is an OS cap on this process, independent of CPU
// model/core count. The process stays in its own job; rate control is removed
// when work ends. No kill-on-close flag, child process, or privilege is needed.
#[cfg(windows)]
mod cpu {
    use super::*;
    use std::{ffi::c_void, sync::OnceLock};
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            info: *const c_void,
            length: u32,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    static JOB: OnceLock<std::result::Result<usize, String>> = OnceLock::new();
    #[repr(C)]
    struct Rate {
        flags: u32,
        rate: u32,
    }
    fn set(percent: u8) -> Result<()> {
        let job = JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
                let error = std::io::Error::last_os_error();
                CloseHandle(job);
                return Err(error.to_string());
            }
            Ok(job as usize)
        });
        let job = job.as_ref().map_err(|e| {
            anyhow::anyhow!(
                "CPU rate control unavailable: {e}. Select 100% CPU to run without an OS cap."
            )
        })?;
        let rate = Rate {
            flags: if percent >= 100 { 0 } else { 1 | 4 },
            rate: percent as u32 * 100,
        };
        ensure!(
            unsafe {
                SetInformationJobObject(
                    *job as *mut c_void,
                    15,
                    &rate as *const Rate as *const c_void,
                    8,
                )
            } != 0,
            "CPU limit could not be applied: {}",
            std::io::Error::last_os_error()
        );
        Ok(())
    }
    pub struct CpuLimit(bool);
    impl CpuLimit {
        pub fn apply(percent: u8) -> Result<Self> {
            ensure!(percent>0,"CPU budget is 0%. Increase it to preview or export; WebP encoding requires CPU work.");
            if percent >= 100 {
                return Ok(Self(false));
            }
            set(percent)?;
            Ok(Self(true))
        }
    }
    impl Drop for CpuLimit {
        fn drop(&mut self) {
            if self.0 {
                let _ = set(100);
            }
        }
    }
}
#[cfg(windows)]
pub use cpu::CpuLimit;
#[cfg(not(windows))]
pub struct CpuLimit;
#[cfg(not(windows))]
impl CpuLimit {
    pub fn apply(percent: u8) -> Result<Self> {
        ensure!(percent > 0, "CPU budget is 0%");
        Ok(Self)
    }
}
