use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

const AGENT_PREFIX: &str = "cafe-debug iosu agent ipx build:";
const RPX_PREFIX: &str = "cafe-debug iosu agent build:";
/// The names agents gave before the toolkit was called cafe-debug
const OLD_AGENT_PREFIX: &str = "wiiu-debug iosu agent build:";
const OLD_UNVERSIONED_AGENT: &str = "wiiu-debug iosu agent";

#[derive(Clone, Deserialize)]
pub struct Package {
    pub schema: u32,
    pub build_id: String,
    pub installer_sha256: String,
    pub plugin_sha256: String,
    #[serde(skip)]
    pub installer: PathBuf,
}

pub fn build_id(name: &str) -> Option<&str> {
    name.strip_prefix(AGENT_PREFIX)
        .or_else(|| name.strip_prefix(RPX_PREFIX))
        .or_else(|| name.strip_prefix(OLD_AGENT_PREFIX))
        .filter(|id| valid_hash(id))
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Package {
    pub fn load() -> Result<Self, String> {
        let folder = if let Some(folder) = std::env::var_os("WIIU_AGENT_UPDATE_DIR") {
            PathBuf::from(folder)
        } else {
            let adjacent = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|parent| parent.join("agent-update")));
            adjacent.filter(|path| path.is_dir()).unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/agent-update")
            })
        };

        Self::from_directory(&folder)
    }

    fn from_directory(folder: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(folder.join("manifest.json"))
            .map_err(|_| "No agent update package is installed with the toolkit.".to_string())?;
        let mut package: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid agent update manifest: {error}"))?;
        package.installer = folder.join("toolkit-install.wuhb");
        package.verify()?;
        Ok(package)
    }

    pub fn verify(&self) -> Result<(), String> {
        self.verified_bytes().map(|_| ())
    }

    fn verified_bytes(&self) -> Result<Vec<u8>, String> {
        if self.schema != 2
            || !valid_hash(&self.build_id)
            || !valid_hash(&self.installer_sha256)
            || !valid_hash(&self.plugin_sha256)
        {
            return Err("Invalid agent update package metadata.".into());
        }

        let metadata = std::fs::metadata(&self.installer)
            .map_err(|error| format!("Cannot read agent installer: {error}"))?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 16 * 1024 * 1024 {
            return Err("Agent installer has an invalid size or file type.".into());
        }

        let bytes = std::fs::read(&self.installer).map_err(|error| error.to_string())?;
        if format!("{:x}", Sha256::digest(&bytes)) != self.installer_sha256 {
            return Err(
                "The agent installer's checksum does not match its package, so the update will not run.".into(),
            );
        }

        Ok(bytes)
    }

    pub fn snapshot(&self) -> Result<PathBuf, String> {
        use std::io::Write;

        let bytes = self.verified_bytes()?;
        let folder = crate::settings::data_directory().join("agent-installers");
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let path = folder.join(format!(
            "{}-{}-{nonce}.wuhb",
            self.installer_sha256,
            std::process::id()
        ));

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| error.to_string())?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|error| error.to_string())?;

        let actual = std::fs::read(&path).map_err(|error| error.to_string())?;
        if actual != bytes {
            return Err(
                "The installer copy saved for this run did not read back correctly.".into(),
            );
        }

        Ok(path)
    }

    pub fn status(&self, name: &str) -> &'static str {
        if name == OLD_UNVERSIONED_AGENT
            || name.starts_with(OLD_AGENT_PREFIX)
            || name.starts_with(RPX_PREFIX)
        {
            "Legacy agent. Restore stock Aroma on a PC, then install 9cafe.ipx on SD."
        } else if build_id(name) == Some(self.build_id.as_str()) {
            "Agent matches the bundled update"
        } else if build_id(name).is_some() {
            "A different agent build is installed"
        } else {
            "The installed agent build is unknown"
        }
    }

    pub fn can_update(&self, name: &str) -> bool {
        name.starts_with(AGENT_PREFIX) && build_id(name).is_some_and(|id| id != self.build_id)
    }

    pub fn marker(&self) -> String {
        format!("RESULT: install success build:{}", self.build_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_identified_agents_offer_updates() {
        let package = Package {
            schema: 2,
            build_id: "a".repeat(64),
            installer_sha256: "b".repeat(64),
            plugin_sha256: "c".repeat(64),
            installer: PathBuf::new(),
        };

        assert!(!package.can_update(OLD_UNVERSIONED_AGENT));
        let legacy = format!("{RPX_PREFIX}{}", "d".repeat(64));
        assert!(!package.can_update(&legacy));
        assert!(package.status(&legacy).contains("Restore stock Aroma"));
        assert!(!package.can_update(&format!("{OLD_AGENT_PREFIX}{}", "d".repeat(64))));
        assert!(!package.can_update(&format!("{OLD_AGENT_PREFIX}{}", package.build_id)));
        assert!(!package.can_update(&format!("{AGENT_PREFIX}{}", package.build_id)));
        assert!(package.can_update(&format!("{AGENT_PREFIX}{}", "d".repeat(64))));
        assert!(!package.can_update("unrecognized agent"));
        assert!(!package.can_update("cafe-debug iosu agent build:development"));
    }

    #[test]
    fn changed_installer_bytes_block_update() {
        let folder = std::env::temp_dir().join(format!(
            "wiiu-update-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&folder).unwrap();
        let installer = folder.join("toolkit-install.wuhb");
        std::fs::write(&installer, b"installer fixture").unwrap();

        let mut package = Package {
            schema: 2,
            build_id: "a".repeat(64),
            installer_sha256: format!("{:x}", Sha256::digest(b"installer fixture")),
            plugin_sha256: "c".repeat(64),
            installer: installer.clone(),
        };

        package.schema = 1;
        assert!(package.verify().is_err());
        package.schema = 2;
        assert!(package.verify().is_ok());
        std::fs::write(&installer, b"changed installer").unwrap();
        assert!(package.verify().unwrap_err().contains("checksum"));
    }
}
