use std::fs;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub console: String,
    pub elf: String,
    pub tab: String,
    pub runs_directory: PathBuf,
    pub auto_connect: bool,
    pub ui_sounds: bool,
    pub reduced_motion: bool,
    pub agent_installation: Option<String>,
    pub launch: crate::launch_view::LaunchPreferences,
    pub memory: crate::memory_view::MemoryPreferences,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            console: protocol::DEFAULT_CONSOLE.into(),
            elf: String::new(),
            tab: "console".into(),
            runs_directory: data_directory().join("runs"),
            auto_connect: true,
            ui_sounds: true,
            reduced_motion: false,
            agent_installation: None,
            launch: Default::default(),
            memory: Default::default(),
        }
    }
}

pub fn data_directory() -> PathBuf {
    history::default_root()
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_path_buf()
}

fn path() -> PathBuf {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    root.join("wiiu-debug/toolkit.json")
}

impl Settings {
    pub fn load() -> (Self, Option<String>) {
        let (mut settings, error) = match fs::read(path()) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(settings) => (settings, None),
                Err(e) => (
                    Self::default(),
                    Some(format!("Preferences could not be read. {e}")),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(format!("Preferences could not be opened. {e}")),
            ),
        };
        if let Ok(console) = std::env::var("WIIU_CONSOLE")
            && !console.trim().is_empty()
        {
            settings.console = console.trim().to_string();
        }
        (settings, error)
    }

    pub fn save(&self) -> Result<(), String> {
        let path = path();
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let staging = path.with_extension(format!("json.{}.{nonce}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)
            .map_err(|error| error.to_string())?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|error| error.to_string())?;
        fs::rename(staging, path).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_preferences_receive_new_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"console":"wiiu","auto_connect":false}"#).unwrap();
        assert_eq!(settings.console, "wiiu");
        assert!(!settings.auto_connect);
        assert_eq!(settings.tab, "console");
        assert!(settings.elf.is_empty());
        assert!(settings.ui_sounds);
        assert!(!settings.reduced_motion);
    }
}
