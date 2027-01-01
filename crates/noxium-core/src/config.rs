//! Small, versioned configuration model with atomic writes.

use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::{Path, PathBuf}};
use thiserror::Error;

const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub version: u32,
    pub theme: String,
    pub launch_on_startup: bool,
    pub gaming: GamingPreferences,
    pub companion: CompanionPreferences,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GamingPreferences {
    pub enabled: bool,
    pub suppress_notifications: bool,
    pub pause_nonessential_surfaces: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompanionPreferences {
    pub enabled: bool,
    pub model: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme: "noxium-dark".into(),
            launch_on_startup: false,
            gaming: GamingPreferences { enabled: false, suppress_notifications: false, pause_nonessential_surfaces: true },
            companion: CompanionPreferences { enabled: false, model: "gemini-2.5-flash".into() },
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("configuration I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuration serialization failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported configuration version {0}")]
    UnsupportedVersion(u32),
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() { return Ok(Self::default()); }
        let config: Self = serde_json::from_slice(&fs::read(path)?)?;
        if config.version != CONFIG_VERSION { return Err(ConfigError::UnsupportedVersion(config.version)); }
        Ok(config)
    }

    /// Write through a sibling temporary file before replacing the destination.
    pub fn save_atomic(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
        let temp = temporary_path(path);
        let bytes = serde_json::to_vec_pretty(self)?;
        let mut file = fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temp, path)?;
        Ok(())
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> Result<(), std::io::Error> {
    fs::rename(from, to)
}

#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> Result<(), std::io::Error> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let from_w: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to_w: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
    let result = unsafe { MoveFileExW(from_w.as_ptr(), to_w.as_ptr(), 0x1 | 0x8) };
    if result == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_are_safe_and_opt_in() {
        let c = AppConfig::default();
        assert!(!c.launch_on_startup);
        assert!(!c.gaming.enabled);
        assert!(!c.companion.enabled);
    }
    #[test]
    fn config_round_trips() {
        let p = std::env::temp_dir().join(format!("noxium-config-{}.json", std::process::id()));
        let config = AppConfig::default();
        config.save_atomic(&p).unwrap();
        assert_eq!(AppConfig::load(&p).unwrap(), config);
        let _ = fs::remove_file(p);
    }
}
