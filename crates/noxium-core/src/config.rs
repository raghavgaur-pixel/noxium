//! Small, versioned configuration model with durable atomic writes.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use thiserror::Error;

const CONFIG_VERSION: u32 = 1;
static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub version: u32,
    pub theme: String,
    pub launch_on_startup: bool,
    pub gaming: GamingPreferences,
    pub companion: CompanionPreferences,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameProfile {
    /// Executable basename only, e.g. "eldenring.exe". Never a process path.
    pub executable: String,
}

impl GameProfile {
    pub fn new(executable: &str) -> Option<Self> {
        let executable = executable.trim();
        if executable.is_empty() || executable.contains('\\\\') || executable.contains('/') {
            return None;
        }
        Some(Self { executable: executable.to_lowercase() })
    }

    pub fn matches(&self, executable: &str) -> bool {
        self.executable.eq_ignore_ascii_case(executable)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GamingPreferences {
    pub enabled: bool,
    pub suppress_notifications: bool,
    pub pause_nonessential_surfaces: bool,
    #[serde(default)]
    pub known_games: Vec<GameProfile>,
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
            gaming: GamingPreferences {
                enabled: false,
                suppress_notifications: false,
                pause_nonessential_surfaces: true,
                known_games: Vec::new(),
            },
            companion: CompanionPreferences { enabled: false, model: "gemini-3.8-flash".into() },
        }
    }
}

#[derive(Deserialize)]
struct ConfigVersion {
    version: u32,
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
        if !path.exists() {
            return Ok(Self::default());
        }

        let bytes = fs::read(path)?;
        let header: ConfigVersion = serde_json::from_slice(&bytes)?;
        if header.version != CONFIG_VERSION {
            return Err(ConfigError::UnsupportedVersion(header.version));
        }

        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Persist through a unique sibling temporary file, then atomically replace the target.
    pub fn save_atomic(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }

        let temp = temporary_path(path);
        let write_result = (|| -> Result<(), std::io::Error> {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
            file.write_all(&serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp);
            return Err(ConfigError::Io(error));
        }

        if let Err(error) = replace_file(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(ConfigError::Io(error));
        }

        Ok(())
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{}.{}.tmp", std::process::id(), sequence));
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
        let config = AppConfig::default();
        assert!(!config.launch_on_startup);
        assert!(!config.gaming.enabled);
        assert!(!config.companion.enabled);
    }

    #[test]
    fn config_round_trips_and_replaces_existing_file() {
        let path = std::env::temp_dir().join(format!(
            "noxium-config-{}-{}.json",
            std::process::id(),
            TEMP_FILE_SEQUENCE.load(Ordering::Relaxed)
        ));

        let config = AppConfig::default();
        config.save_atomic(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), config);

        let mut updated = config.clone();
        updated.theme = "noxium-test".into();
        updated.save_atomic(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), updated);

        let _ = fs::remove_file(path);
    }

    #[test]
    fn older_config_without_known_games_remains_compatible() {
        let older = r#"{
            "version": 1,
            "theme": "noxium-dark",
            "launch_on_startup": false,
            "gaming": {
                "enabled": false,
                "suppress_notifications": false,
                "pause_nonessential_surfaces": true
            },
            "companion": {
                "enabled": false,
                "model": "gemini-3.8-flash"
            }
        }"#;
        let config: AppConfig = serde_json::from_str(older).unwrap();
        assert!(config.gaming.known_games.is_empty());
    }

    #[test]
    fn game_profiles_only_accept_executable_basenames() {
        let profile = GameProfile::new("EldenRing.EXE").unwrap();
        assert_eq!(profile.executable, "eldenring.exe");
        assert!(profile.matches("ELDENRING.exe"));
        assert!(GameProfile::new("").is_none());
        assert!(GameProfile::new(r"C:\Games\game.exe").is_none());
    }

    #[test]
    fn unsupported_versions_fail_closed() {
        let path = std::env::temp_dir().join(format!("noxium-invalid-{}.json", std::process::id()));
        fs::write(&path, r#"{"version":999}"#).unwrap();
        assert!(matches!(AppConfig::load(&path), Err(ConfigError::UnsupportedVersion(999))));
        let _ = fs::remove_file(path);
    }
}
