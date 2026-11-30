use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use protocol::{Client, MAX_READ, SdList, SdRead};

pub fn list(client: &mut Client, path: &str) -> Result<(), String> {
    let mut offset = 0u32;

    loop {
        let page = client
            .list_sd(path, offset)
            .map_err(|error| format!("list {path}: {error}"))?;
        let SdList::Entries {
            next_offset,
            entries,
        } = page
        else {
            let SdList::Failed(status) = page else {
                unreachable!()
            };
            return Err(format!(
                "list {path}: the console file system returned {status:#010x}"
            ));
        };

        for entry in entries {
            let kind = if entry.directory { "dir " } else { "file" };
            println!("{kind} {:>10}  {}", entry.size, entry.name);
        }

        match next_offset {
            Some(next) if next > offset => offset = next,
            Some(_) => return Err("the agent returned a non-advancing directory page".into()),
            None => break,
        }
    }

    Ok(())
}

pub fn get(client: &mut Client, remote: &str, local: &Path) -> Result<(), String> {
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(local)
        .map_err(|error| format!("{}: {error}", local.display()))?;

    let mut offset = 0u32;
    let mut expected_size = None;

    loop {
        match client
            .read_sd(remote, offset, MAX_READ)
            .map_err(|error| format!("read {remote}: {error}"))?
        {
            SdRead::Data { size, bytes } => {
                if let Some(expected) = expected_size {
                    if size != expected {
                        return Err(format!(
                            "{remote} changed size during download ({expected} to {size})"
                        ));
                    }
                } else {
                    expected_size = Some(size);
                }

                let remaining = size.saturating_sub(offset);
                let wanted = remaining.min(MAX_READ) as usize;
                if bytes.len() != wanted {
                    return Err(format!(
                        "{remote}: expected {wanted} bytes at offset {offset:#x}, received {}",
                        bytes.len()
                    ));
                }

                output
                    .write_all(&bytes)
                    .map_err(|error| format!("{}: {error}", local.display()))?;
                offset = offset
                    .checked_add(bytes.len() as u32)
                    .ok_or("download size exceeds 4 GiB")?;

                if offset == size {
                    break;
                }
                if bytes.is_empty() {
                    return Err(format!(
                        "{remote}: read stopped at offset {offset:#x} of {size:#x}"
                    ));
                }
            }
            SdRead::Refused => return Err(format!("the agent refused SD path `{remote}`")),
            SdRead::Failed(status) => {
                return Err(format!(
                    "read {remote}: the console file system returned {status:#010x}"
                ));
            }
        }
    }

    output
        .flush()
        .map_err(|error| format!("{}: {error}", local.display()))?;
    eprintln!("wrote {offset} bytes to {}", local.display());

    Ok(())
}
