//! `archive list` and `archive fetch`: the console's fatal log archive, read through the agent
use std::fs;
use std::path::Path;

use protocol::{Client, LogFile};

const META_FILE: &str = "meta.bin";

/// One line per file: name, size, and the time words of the directory entry in hexadecimal
pub fn format_list(files: &[LogFile]) -> String {
    let mut text = String::new();

    for file in files {
        text.push_str(&format!(
            "{:<10} {:>8}  created {:#018x}  modified {:#018x}\n",
            file.name, file.size, file.created, file.modified
        ));
    }

    text
}

/// The lifetime count of fatal errors: the first big-endian word of `meta.bin`
pub fn lifetime_count(meta: &[u8]) -> Option<u32> {
    let bytes: [u8; 4] = meta.get(..4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

/// The agent only lists plain names; a name that could leave the directory is not written
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0'])
}

pub fn list(client: &mut Client) -> Result<(), String> {
    let files = client
        .list_system_logs()
        .map_err(|error| format!("list: {error}"))?;
    print!("{}", format_list(&files));
    Ok(())
}

pub fn fetch(client: &mut Client, directory: &Path) -> Result<(), String> {
    let files = client
        .list_system_logs()
        .map_err(|error| format!("list: {error}"))?;
    fs::create_dir_all(directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut lifetime = None;

    for file in &files {
        if !is_plain_name(&file.name) {
            return Err(format!("the console listed the file name `{}`", file.name));
        }
        let bytes = client
            .read_system_log(&file.name)
            .map_err(|error| format!("{}: {error}", file.name))?;
        let path = directory.join(&file.name);
        fs::write(&path, &bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        if file.name == META_FILE {
            lifetime = lifetime_count(&bytes);
        }
    }

    eprintln!("wrote {} files to {}", files.len(), directory.display());

    match lifetime {
        Some(count) => println!("fatal errors in the console's lifetime: {count}"),
        None => println!("no usable {META_FILE} in the archive"),
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_has_a_line_per_file() {
        let files = [
            LogFile {
                name: "meta.bin".into(),
                size: 4,
                created: 0x1,
                modified: 0xabc,
            },
            LogFile {
                name: "87.log".into(),
                size: 12000,
                created: 0,
                modified: u64::MAX,
            },
        ];

        assert_eq!(
            format_list(&files),
            "meta.bin          4  created 0x0000000000000001  modified 0x0000000000000abc\n\
             87.log        12000  created 0x0000000000000000  modified 0xffffffffffffffff\n"
        );
        assert_eq!(format_list(&[]), "");
    }

    #[test]
    fn lifetime_count_is_the_first_word() {
        assert_eq!(lifetime_count(&[0, 0, 1, 0x1e]), Some(286));
        assert_eq!(lifetime_count(&[0, 0, 1, 0x1e, 9]), Some(286));
        assert_eq!(lifetime_count(&[0, 0, 1]), None);
        assert_eq!(lifetime_count(&[]), None);
    }

    #[test]
    fn names_that_leave_the_directory_are_refused() {
        for name in ["87.log", "meta.bin", "0.dsc"] {
            assert!(is_plain_name(name), "{name}");
        }
        for name in ["", ".", "..", ".x", "a/b", "../a", "a\\b", "a\0"] {
            assert!(!is_plain_name(name), "{name:?}");
        }
    }
}
