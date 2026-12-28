use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, Write};
use std::path::Path;

use protocol::{
    Client, Error, ErrorCode, MAX_READ, MAX_SD_WRITE, SdEntry, SdList, SdRead, SdStatus, SdWrite,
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

/// A failed read. `Entry` leaves the connection usable, so `pull` can go on to the next entry
enum Failure {
    Entry(String),
    Connection(String),
}

impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Entry(message) | Failure::Connection(message) => message,
        }
    }
}

fn request_failure(what: String, error: Error) -> Failure {
    let message = format!("{what}: {error}");
    match error {
        Error::SdPathRefused(_) => Failure::Entry(message),
        _ => Failure::Connection(message),
    }
}

fn local_failure(path: &Path, error: std::io::Error) -> Failure {
    Failure::Entry(format!("{}: {error}", path.display()))
}

/// Every entry of a directory, across the agent's pages
fn entries(client: &mut Client, path: &str) -> Result<Vec<SdEntry>, Failure> {
    let mut all = Vec::new();
    let mut offset = 0u32;

    loop {
        let page = client
            .list_sd(path, offset)
            .map_err(|error| request_failure(format!("list {path}"), error))?;
        let (next_offset, entries) = match page {
            SdList::Entries {
                next_offset,
                entries,
            } => (next_offset, entries),
            SdList::Failed(status) => {
                return Err(Failure::Entry(format!(
                    "list {path}: the console file system returned {status:#010x}"
                )));
            }
        };
        all.extend(entries);

        match next_offset {
            Some(next) if next > offset => offset = next,
            Some(_) => {
                return Err(Failure::Connection(
                    "the agent returned a non-advancing directory page".into(),
                ));
            }
            None => return Ok(all),
        }
    }
}

pub fn list(client: &mut Client, path: &str) -> Result<(), String> {
    for entry in entries(client, path)? {
        let kind = if entry.directory { "dir " } else { "file" };
        println!("{kind} {:>10}  {}", entry.size, entry.name);
    }
    Ok(())
}

#[derive(Default)]
struct Pulled {
    files: u64,
    bytes: u64,
    skipped: u64,
    failed: u64,
}

/// Copies a directory tree to `local`. A file that is already there with the same size is kept, and
/// a download gets its name only once it is complete, so an interrupted run can be repeated.
/// Entries that cannot be copied are reported and the rest are still copied.
pub fn pull(client: &mut Client, remote: &str, local: &Path) -> Result<(), String> {
    // Listed before anything is made locally, so a path that is a file or missing leaves no folder
    let listing = entries(client, remote)?;
    let mut pulled = Pulled::default();
    pull_directory(client, remote, local, &listing, &mut pulled)?;
    eprintln!(
        "pulled {} files ({} bytes), kept {} already present",
        pulled.files, pulled.bytes, pulled.skipped
    );
    if pulled.failed > 0 {
        return Err(format!(
            "pull {remote}: {} entries could not be copied",
            pulled.failed
        ));
    }
    Ok(())
}

fn pull_directory(
    client: &mut Client,
    remote: &str,
    local: &Path,
    listing: &[SdEntry],
    pulled: &mut Pulled,
) -> Result<(), Failure> {
    fs::create_dir_all(local).map_err(|error| local_failure(local, error))?;
    for entry in listing {
        let remote_path = format!("{remote}/{}", entry.name);
        let local_path = local.join(&entry.name);
        let result = if cfg!(windows) && !is_windows_name(&entry.name) {
            Err(Failure::Entry(format!(
                "{remote_path}: Windows cannot use this name"
            )))
        } else if entry.directory {
            entries(client, &remote_path).and_then(|listing| {
                pull_directory(client, &remote_path, &local_path, &listing, pulled)
            })
        } else if fs::metadata(&local_path)
            .is_ok_and(|have| have.is_file() && have.len() == u64::from(entry.size))
        {
            pulled.skipped += 1;
            Ok(())
        } else {
            // The console may have a file of its own called `<name>.part`
            let mut partial = format!("{}.part", entry.name);
            while listing.iter().any(|other| other.name == partial) {
                partial.push_str(".part");
            }
            pull_file(client, &remote_path, &local.join(partial), &local_path).map(|bytes| {
                pulled.files += 1;
                pulled.bytes += u64::from(bytes);
            })
        };
        match result {
            Ok(()) => {}
            Err(Failure::Entry(message)) => {
                eprintln!("{message}");
                pulled.failed += 1;
            }
            Err(failure) => return Err(failure),
        }
    }
    Ok(())
}

/// `C:x` names another drive, `a:b` a stream of `a`, and trailing dots and spaces are dropped.
/// The protocol has already refused separators, `.` and `..`
fn is_windows_name(name: &str) -> bool {
    !name.contains(':') && !name.ends_with(['.', ' '])
}

fn pull_file(
    client: &mut Client,
    remote: &str,
    partial: &Path,
    local: &Path,
) -> Result<u32, Failure> {
    match fs::remove_file(partial) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(local_failure(partial, error));
        }
        _ => {}
    }
    let mut output = create(partial).map_err(|error| local_failure(partial, error))?;
    let result = download(client, remote, &mut output, partial).and_then(|size| {
        // Without this a power loss can leave the full size with missing contents
        output
            .sync_all()
            .map_err(|error| local_failure(partial, error))?;
        fs::rename(partial, local).map_err(|error| local_failure(local, error))?;
        Ok(size)
    });
    if result.is_err() {
        // The next run removes it too, so a failure to do so now does not matter
        let _ = fs::remove_file(partial);
    }
    result
}

fn create(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

pub fn get(client: &mut Client, remote: &str, local: &Path) -> Result<(), String> {
    let mut output = create(local).map_err(|error| format!("{}: {error}", local.display()))?;
    let size = download(client, remote, &mut output, local)?;
    eprintln!("wrote {size} bytes to {}", local.display());
    Ok(())
}

/// Writes the whole console file to `output`, which is at `local`, and returns its size
fn download(
    client: &mut Client,
    remote: &str,
    output: &mut File,
    local: &Path,
) -> Result<u32, Failure> {
    let mut offset = 0u32;
    let mut expected_size = None;

    loop {
        match client
            .read_sd(remote, offset, MAX_READ)
            .map_err(|error| request_failure(format!("read {remote}"), error))?
        {
            SdRead::Data { size, bytes } => {
                if let Some(expected) = expected_size {
                    if size != expected {
                        return Err(Failure::Entry(format!(
                            "{remote} changed size during download ({expected} to {size})"
                        )));
                    }
                } else {
                    expected_size = Some(size);
                }

                let remaining = size.saturating_sub(offset);
                let wanted = remaining.min(MAX_READ) as usize;
                if bytes.len() != wanted {
                    return Err(Failure::Connection(format!(
                        "{remote}: expected {wanted} bytes at offset {offset:#x}, received {}",
                        bytes.len()
                    )));
                }

                output
                    .write_all(&bytes)
                    .map_err(|error| local_failure(local, error))?;
                offset = offset
                    .checked_add(bytes.len() as u32)
                    .ok_or_else(|| Failure::Entry("download size exceeds 4 GiB".into()))?;

                if offset == size {
                    break;
                }
                if bytes.is_empty() {
                    return Err(Failure::Entry(format!(
                        "{remote}: read stopped at offset {offset:#x} of {size:#x}"
                    )));
                }
            }
            SdRead::Refused => {
                return Err(Failure::Entry(format!(
                    "the agent refused SD path `{remote}`"
                )));
            }
            SdRead::Failed(status) => {
                return Err(Failure::Entry(format!(
                    "read {remote}: the console file system returned {status:#010x}"
                )));
            }
        }
    }

    output
        .flush()
        .map_err(|error| local_failure(local, error))?;

    Ok(offset)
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

#[cfg(test)]
mod tests {
    use super::is_windows_name;

    #[test]
    fn windows_names_that_would_land_elsewhere_are_refused() {
        for name in ["C:x", "a.bin:stream", ".. ", "a."] {
            assert!(!is_windows_name(name), "{name}");
        }
        assert!(is_windows_name("title.tik"));
    }
}
