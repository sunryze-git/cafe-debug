use std::path::{Path, PathBuf};

/// Printed by the launcher just before it asks the system to start Wii Mode.
pub const MARKER: &str = "vwii-launch: launching";

const PROGRAM: &str = "vwii-launch.wuhb";

pub fn launcher() -> Result<PathBuf, String> {
    let folder = if let Some(folder) = std::env::var_os("WIIU_WII_MODE_DIR") {
        PathBuf::from(folder)
    } else {
        let adjacent = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|parent| parent.join("wii-mode")));
        adjacent.filter(|path| path.is_dir()).unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/vwii-launch")
        })
    };
    from_directory(&folder)
}

fn from_directory(folder: &Path) -> Result<PathBuf, String> {
    let path = folder.join(PROGRAM);
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() && metadata.len() > 0 && metadata.len() <= 16 << 20 => {
            Ok(path)
        }
        _ => Err("No Wii Mode launcher is installed with this desktop.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_nonempty_launcher_file_is_accepted() {
        let folder = std::env::temp_dir().join(format!("wiiu-wii-mode-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(from_directory(&folder).is_err());
        std::fs::write(folder.join(PROGRAM), b"").unwrap();
        assert!(from_directory(&folder).is_err());
        std::fs::write(folder.join(PROGRAM), b"launcher").unwrap();
        assert_eq!(from_directory(&folder).unwrap(), folder.join(PROGRAM));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
