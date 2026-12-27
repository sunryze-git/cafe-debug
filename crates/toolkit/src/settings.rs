use std::fs;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub console: String,
    pub recent_consoles: Vec<String>,
    pub elf: String,
    pub tab: String,
    pub runs_directory: PathBuf,
    pub auto_connect: bool,
    pub ui_sounds: bool,
    pub reduced_motion: bool,
    pub appearance: crate::theme::Appearance,
    pub accent: crate::theme::Accent,
    pub text_size: crate::theme::TextSize,
    pub agent_installation: Option<String>,
    pub launch: crate::launch_view::LaunchPreferences,
    pub memory: crate::memory_view::MemoryPreferences,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            console: String::new(),
            recent_consoles: Vec::new(),
            elf: String::new(),
            tab: "console".into(),
            runs_directory: data_directory().join("runs"),
            auto_connect: true,
            ui_sounds: true,
            reduced_motion: false,
            appearance: Default::default(),
            accent: Default::default(),
            text_size: Default::default(),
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
    let root = history::config_home();
    history::product_directory(&root).join("toolkit.json")
}

impl Settings {
    pub fn remember_console(&mut self, console: &str) {
        let console = console.trim();
        if console.is_empty() {
            return;
        }

        self.recent_consoles
            .retain(|recent| recent.trim() != console);
        self.recent_consoles.insert(0, console.to_string());
        self.recent_consoles.truncate(8);
    }

    pub fn load() -> (Self, Option<String>) {
        let (mut settings, error) = match fs::read(path()) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(settings) => (settings, None),
                Err(e) => (
                    Self::default(),
                    Some(format!("Settings could not be read. {e}")),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(format!("Settings could not be opened. {e}")),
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
        assert!(settings.recent_consoles.is_empty());
        assert!(settings.elf.is_empty());
        assert!(settings.ui_sounds);
        assert!(!settings.reduced_motion);
        assert_eq!(settings.appearance, crate::theme::Appearance::System);
        assert_eq!(settings.accent, crate::theme::Accent::Cyan);
    }

    #[test]
    fn recent_consoles_are_trimmed_deduplicated_and_limited() {
        let mut settings = Settings::default();
        for index in 0..10 {
            settings.remember_console(&format!(" console-{index} "));
        }

        settings.remember_console(" console-8 ");
        settings.remember_console("   ");

        assert_eq!(settings.recent_consoles.len(), 8);
        assert_eq!(settings.recent_consoles[0], "console-8");
        assert_eq!(settings.recent_consoles[1], "console-9");
        assert_eq!(settings.recent_consoles.last().unwrap(), "console-2");
    }
}
