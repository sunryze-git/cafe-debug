use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const ASSETS: [Asset; 12] = [
    Asset {
        name: "CafeStd.ttf",
        max_size: 16 * 1024 * 1024,
        kind: Kind::Font,
    },
    Asset {
        name: "navigate.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "confirm.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "back.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "startup.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_CMN_SELECT_DPD.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_CMN_DECIDE_2.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_CMN_CANCEL_2.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_MEN_CUBE_APPEAR.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_MEN_DIALOG_PRESENT.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_CMN_FINISH_2.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
    Asset {
        name: "SE_CMN_WAITING.wav",
        max_size: 4 * 1024 * 1024,
        kind: Kind::Wave,
    },
];

#[derive(Clone, Copy)]
struct Asset {
    name: &'static str,
    max_size: usize,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Font,
    Wave,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub imported: Vec<String>,
    pub unchanged: Vec<String>,
}

struct Pending<'a> {
    asset: &'a Asset,
    bytes: Vec<u8>,
}

pub fn directory() -> PathBuf {
    std::env::var_os("WIIU_UI_ASSETS")
        .filter(|directory| !directory.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::settings::data_directory().join("system-ui"))
}

/// Imports recognized Wii U UI assets after validating every selected file.
/// SFNT/WAV validation establishes format structure, not asset origin or authenticity.
pub fn import_from(source: &Path) -> Result<ImportReport, String> {
    import_into(source, &directory())
}

fn import_into(source: &Path, destination: &Path) -> Result<ImportReport, String> {
    if !source.is_dir() {
        return Err(format!(
            "The chosen folder does not exist or is not a folder: {}",
            source.display()
        ));
    }

    let mut pending = Vec::new();
    for asset in &ASSETS {
        let path = source.join(asset.name);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Could not inspect {}: {error}", path.display())),
        };

        if !metadata.is_file() {
            return Err(format!("{} is not a regular file", path.display()));
        }

        if metadata.len() > asset.max_size as u64 {
            return Err(format!(
                "{} is too large ({} bytes; maximum {})",
                asset.name,
                metadata.len(),
                asset.max_size
            ));
        }

        let bytes = read_bounded(&path, asset.max_size)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        if bytes.len() > asset.max_size {
            return Err(format!(
                "{} grew beyond the size limit while being read",
                asset.name
            ));
        }

        validate(asset, &bytes)?;
        pending.push(Pending { asset, bytes });
    }

    if pending.is_empty() {
        return Err(format!(
            "No Wii U font or sounds found in {}. Expected CafeStd.ttf, navigate.wav, confirm.wav, back.wav, startup.wav, or Wii U menu sound files such as SE_CMN_DECIDE_2.wav",
            source.display()
        ));
    }

    let mut report = ImportReport::default();
    for item in &pending {
        let target = destination.join(item.asset.name);
        match read_bounded(&target, item.asset.max_size) {
            Ok(existing) if existing == item.bytes => report.unchanged.push(item.asset.name.into()),
            Ok(_) => {
                return Err(format!(
                    "{} already exists with different contents. Move it out of the way, then import again",
                    target.display()
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Could not inspect {}: {error}", target.display())),
        }
    }

    fs::create_dir_all(destination).map_err(|error| {
        format!(
            "Could not create asset folder {}: {error}",
            destination.display()
        )
    })?;
    for item in pending {
        if report.unchanged.iter().any(|name| name == item.asset.name) {
            continue;
        }

        let target = destination.join(item.asset.name);
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| partial_error(&report, &target, error))?;
        output
            .write_all(&item.bytes)
            .map_err(|error| partial_error(&report, &target, error))?;
        output
            .flush()
            .map_err(|error| partial_error(&report, &target, error))?;
        report.imported.push(item.asset.name.into());
    }

    Ok(report)
}

fn read_bounded(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn partial_error(report: &ImportReport, path: &Path, error: io::Error) -> String {
    let imported = if report.imported.is_empty() {
        "none".to_string()
    } else {
        report.imported.join(", ")
    };

    format!(
        "Import stopped at {}: {error}. Imported before the error: {imported}",
        path.display()
    )
}

fn validate(asset: &Asset, bytes: &[u8]) -> Result<(), String> {
    match asset.kind {
        Kind::Font => validate_font(asset.name, bytes),
        Kind::Wave => validate_wave(asset.name, bytes),
    }
}

fn validate_font(name: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 12 {
        return Err(format!("{name} is truncated (expected an SFNT header)"));
    }
    if !matches!(
        &bytes[..4],
        b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"typ1"
    ) {
        return Err(format!("{name} has an unsupported font signature"));
    }
    let tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    let directory_end = 12_usize
        .checked_add(tables.saturating_mul(16))
        .ok_or_else(|| format!("{name} has an invalid font table count"))?;
    if tables == 0 || directory_end > bytes.len() {
        return Err(format!("{name} has a truncated SFNT table directory"));
    }
    Ok(())
}

fn validate_wave(name: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 44 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(format!("{name} is truncated or is not a RIFF/WAVE file"));
    }

    let riff_end = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize + 8;
    if riff_end > bytes.len() || riff_end < 12 {
        return Err(format!("{name} has an invalid RIFF size"));
    }

    let mut offset = 12;
    let mut has_format = false;
    let mut has_audio = false;

    while offset + 8 <= riff_end {
        let chunk_name = &bytes[offset..offset + 4];
        let chunk_size =
            u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let content_start = offset + 8;
        let content_end = content_start
            .checked_add(chunk_size)
            .ok_or_else(|| format!("{name} has an invalid WAV chunk size"))?;
        if content_end > riff_end {
            return Err(format!("{name} has a truncated WAV chunk"));
        }

        if chunk_name == b"fmt " {
            has_format = chunk_size >= 16;
        }

        if chunk_name == b"data" {
            has_audio = chunk_size > 0;
        }

        offset = content_end
            .checked_add(chunk_size & 1)
            .ok_or_else(|| format!("{name} has an invalid WAV chunk alignment"))?;
    }

    if offset != riff_end || !has_format || !has_audio {
        return Err(format!(
            "{name} is missing a complete WAV format or audio chunk"
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct TestDirs(PathBuf);
    impl TestDirs {
        fn new() -> Self {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "wiiu-ui-assets-{}-{time}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn source(&self) -> PathBuf {
            self.0.join("source")
        }
        fn destination(&self) -> PathBuf {
            self.0.join("destination")
        }
    }
    impl Drop for TestDirs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn valid_font() -> Vec<u8> {
        let mut bytes = b"\x00\x01\x00\x00".to_vec();
        bytes.extend_from_slice(&1_u16.to_be_bytes());
        bytes.extend_from_slice(&[0; 6]);
        bytes.extend_from_slice(b"name");
        bytes.extend_from_slice(&[0; 12]);
        bytes
    }
    fn valid_wave() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&38_u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&22_050_u32.to_le_bytes());
        bytes.extend_from_slice(&44_100_u32.to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&2_u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 2]);
        bytes
    }

    #[test]
    fn imports_valid_assets_and_is_idempotent() {
        let dirs = TestDirs::new();
        fs::create_dir_all(dirs.source()).unwrap();
        let font = valid_font();
        let wave = valid_wave();
        fs::write(dirs.source().join("CafeStd.ttf"), &font).unwrap();
        fs::write(dirs.source().join("navigate.wav"), &wave).unwrap();

        let first = import_into(&dirs.source(), &dirs.destination()).unwrap();
        assert_eq!(first.imported, ["CafeStd.ttf", "navigate.wav"]);
        assert!(first.unchanged.is_empty());
        assert_eq!(
            fs::read(dirs.destination().join("CafeStd.ttf")).unwrap(),
            font
        );
        assert_eq!(
            fs::read(dirs.destination().join("navigate.wav")).unwrap(),
            wave
        );

        let second = import_into(&dirs.source(), &dirs.destination()).unwrap();
        assert!(second.imported.is_empty());
        assert_eq!(second.unchanged, ["CafeStd.ttf", "navigate.wav"]);
    }

    #[test]
    fn validates_all_files_before_writing_anything() {
        let dirs = TestDirs::new();
        fs::create_dir_all(dirs.source()).unwrap();
        fs::write(dirs.source().join("CafeStd.ttf"), valid_font()).unwrap();
        fs::write(dirs.source().join("navigate.wav"), b"RIFFbroken").unwrap();
        assert!(import_into(&dirs.source(), &dirs.destination()).is_err());
        assert!(!dirs.destination().exists());
    }

    #[test]
    fn rejects_empty_source_invalid_signatures_and_oversized_files() {
        let dirs = TestDirs::new();
        fs::create_dir_all(dirs.source()).unwrap();
        fs::write(dirs.source().join("notes.txt"), b"ignored").unwrap();
        assert!(
            import_into(&dirs.source(), &dirs.destination())
                .unwrap_err()
                .contains("No Wii U font or sounds found")
        );

        fs::write(dirs.source().join("CafeStd.ttf"), b"not-a-font-data").unwrap();
        assert!(
            import_into(&dirs.source(), &dirs.destination())
                .unwrap_err()
                .contains("signature")
        );

        fs::write(dirs.source().join("CafeStd.ttf"), valid_font()).unwrap();
        fs::write(
            dirs.source().join("confirm.wav"),
            vec![0; 4 * 1024 * 1024 + 1],
        )
        .unwrap();
        assert!(
            import_into(&dirs.source(), &dirs.destination())
                .unwrap_err()
                .contains("too large")
        );
    }

    #[test]
    fn refuses_to_overwrite_different_existing_assets() {
        let dirs = TestDirs::new();
        fs::create_dir_all(dirs.source()).unwrap();
        fs::create_dir_all(dirs.destination()).unwrap();
        fs::write(dirs.source().join("navigate.wav"), valid_wave()).unwrap();
        fs::write(dirs.destination().join("navigate.wav"), b"user asset").unwrap();

        assert!(
            import_into(&dirs.source(), &dirs.destination())
                .unwrap_err()
                .contains("already exists with different contents")
        );
        assert_eq!(
            fs::read(dirs.destination().join("navigate.wav")).unwrap(),
            b"user asset"
        );
    }

    #[test]
    fn missing_or_non_directory_source_reports_a_clear_error() {
        let dirs = TestDirs::new();
        assert!(
            import_into(&dirs.source(), &dirs.destination())
                .unwrap_err()
                .contains("is not a folder")
        );
    }

    #[cfg(unix)]
    #[test]
    fn follows_a_source_file_symlink_inside_the_selected_folder() {
        use std::os::unix::fs::symlink;

        let dirs = TestDirs::new();
        fs::create_dir_all(dirs.source()).unwrap();
        let original = dirs.0.join("original.wav");
        fs::write(&original, valid_wave()).unwrap();
        symlink(original, dirs.source().join("navigate.wav")).unwrap();

        let imported = import_into(&dirs.source(), &dirs.destination()).unwrap();
        assert_eq!(imported.imported, ["navigate.wav"]);
    }
}
