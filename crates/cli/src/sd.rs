use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::Path;

use protocol::{
    Client, Error, ErrorCode, MAX_READ, MAX_SD_WRITE, SdList, SdRead, SdStatus, SdWrite,
};

fn write_error(what: &str, error: Error) -> String {
    match error {
        Error::Agent(ErrorCode::UnknownType) => {
            format!("{what}: the console's agent is too old for SD writes. Update it")
        }
        error => format!("{what}: {error}"),
    }
}

fn change(what: &str, result: Result<SdStatus, Error>) -> Result<(), String> {
    match result.map_err(|error| write_error(what, error))? {
        SdStatus::Done => Ok(()),
        SdStatus::Refused => Err(format!("{what}: the agent refused the request")),
        SdStatus::Failed(status) => Err(format!(
            "{what}: the console file system returned {status:#010x}"
        )),
    }
}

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

pub fn put(client: &mut Client, local: &Path, remote: &str) -> Result<(), String> {
    let mut input = File::open(local).map_err(|error| format!("{}: {error}", local.display()))?;
    let size = input
        .metadata()
        .map_err(|error| format!("{}: {error}", local.display()))?
        .len();
    let size =
        u32::try_from(size).map_err(|_| format!("{}: larger than 4 GiB", local.display()))?;
    let what = format!("put {remote}");
    let mut buffer = vec![0; MAX_SD_WRITE as usize];
    let mut offset = 0u32;
    loop {
        let length = (size - offset).min(MAX_SD_WRITE);
        let chunk = &mut buffer[..length as usize];
        input
            .read_exact(chunk)
            .map_err(|error| format!("{}: {error}", local.display()))?;
        match client
            .write_sd(remote, offset, chunk)
            .map_err(|error| write_error(&what, error))?
        {
            SdWrite::Written { .. } => {}
            SdWrite::Refused => {
                return Err(format!(
                    "{what}: the agent refused the write at offset {offset:#x}"
                ));
            }
            SdWrite::Failed(status) => {
                return Err(format!(
                    "{what}: the console file system returned {status:#010x}"
                ));
            }
        }
        offset += length;
        if offset == size {
            break;
        }
    }
    verify(client, remote, &mut input, size)?;
    eprintln!("wrote {size} bytes to {remote}");
    Ok(())
}

/// Reads the uploaded file back and compares it with the local file
fn verify(client: &mut Client, remote: &str, input: &mut File, size: u32) -> Result<(), String> {
    input
        .rewind()
        .map_err(|error| format!("rewind local file: {error}"))?;
    let mut expected = vec![0; MAX_READ as usize];
    let mut offset = 0u32;
    loop {
        let length = (size - offset).min(MAX_READ);
        let expected = &mut expected[..length as usize];
        input
            .read_exact(expected)
            .map_err(|error| format!("read local file: {error}"))?;
        match client
            .read_sd(remote, offset, length)
            .map_err(|error| format!("verify {remote}: {error}"))?
        {
            SdRead::Data {
                size: remote_size,
                bytes,
            } if remote_size == size && bytes == expected => {}
            SdRead::Data {
                size: remote_size, ..
            } if remote_size != size => {
                return Err(format!(
                    "verify {remote}: the file on the console is {remote_size} bytes, not {size}"
                ));
            }
            SdRead::Data { .. } => {
                return Err(format!(
                    "verify {remote}: the file on the console differs from the local file in the {length} bytes at offset {offset:#x}"
                ));
            }
            SdRead::Refused => return Err(format!("the agent refused SD path `{remote}`")),
            SdRead::Failed(status) => {
                return Err(format!(
                    "verify {remote}: the console file system returned {status:#010x}"
                ));
            }
        }
        offset += length;
        if offset == size {
            return Ok(());
        }
    }
}

pub fn remove(client: &mut Client, path: &str) -> Result<(), String> {
    change(&format!("rm {path}"), client.remove_sd(path))
}

pub fn rename(client: &mut Client, from: &str, to: &str) -> Result<(), String> {
    change(&format!("mv {from}"), client.rename_sd(from, to))
}

pub fn make_directory(client: &mut Client, path: &str) -> Result<(), String> {
    change(&format!("mkdir {path}"), client.make_sd_directory(path))
}
