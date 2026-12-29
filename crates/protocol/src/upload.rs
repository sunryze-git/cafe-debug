use std::fs::File;
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Client, MAX_READ, SdRead, SdStatus};

fn upload_path_exists(client: &mut Client, path: &str) -> Result<bool, String> {
    match client.read_sd(path, 0, 1).map_err(|error| match error {
        crate::Error::Agent(crate::ErrorCode::UnknownType) => {
            "the console's agent is too old for SD writes. Update it".to_string()
        }
        _ => error.to_string(),
    })? {
        SdRead::Data { .. } => Ok(true),
        SdRead::Failed(0xfffc_ffe9) => Ok(false),
        SdRead::Failed(status) => Err(format!("Could not check SD path `{path}` ({status:#010x})")),
        SdRead::Refused => Err(format!("The agent refused SD path `{path}`")),
    }
}

/// A verified sibling is published only after every chunk arrived. The original
/// remains recoverable by name if the connection drops between FSA renames.
pub struct SdUpload<'a> {
    destination: &'a str,
    temporary: String,
    backup: String,
}

impl<'a> SdUpload<'a> {
    pub fn begin(client: &mut Client, path: &'a str) -> Result<Self, String> {
        crate::client::validate_sd_write_path(path).map_err(|error| error.to_string())?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        for _ in 0..1024 {
            let suffix = NEXT.fetch_add(1, Ordering::Relaxed);
            let base = format!(
                "{parent}/.cafe-debug-upload-{}-{suffix}",
                std::process::id()
            );
            let temporary = format!("{base}.tmp");
            let backup = format!("{base}.bak");
            if !temporary.eq_ignore_ascii_case(path)
                && !backup.eq_ignore_ascii_case(path)
                && !upload_path_exists(client, &temporary)?
                && !upload_path_exists(client, &backup)?
            {
                return Ok(Self {
                    destination: path,
                    temporary,
                    backup,
                });
            }
        }
        Err("Could not find unused SD upload staging names".into())
    }

    pub fn temporary(&self) -> &str {
        &self.temporary
    }

    /// Reads the uploaded file back and compares it with the local file
    pub fn verify(
        &self,
        client: &mut Client,
        input: &mut File,
        size: u32,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), String> {
        let remote = &self.temporary;
        input
            .rewind()
            .map_err(|error| format!("rewind local file: {error}"))?;
        let mut expected = vec![0; MAX_READ as usize];
        let mut offset = 0u32;
        loop {
            if cancelled() {
                return Err("Upload cancelled during verification".into());
            }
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

    pub fn commit(self, client: &mut Client) -> Result<(), String> {
        let Self {
            destination,
            temporary,
            backup,
        } = self;
        let had_original = upload_path_exists(client, destination)?;
        let recovery = |error| {
            format!(
                "Could not confirm the upload of {destination}. Check {backup} and {temporary} on the card. {error}"
            )
        };
        if had_original
            && client.rename_sd(destination, &backup).map_err(recovery)? != SdStatus::Done
        {
            return Err(format!(
                "Could not preserve {destination}. The upload is at {temporary}."
            ));
        }
        if client
            .rename_sd(&temporary, destination)
            .map_err(recovery)?
            != SdStatus::Done
        {
            if had_original
                && client.rename_sd(&backup, destination).map_err(recovery)? != SdStatus::Done
            {
                return Err(format!(
                    "Could not restore {destination}. The original is at {backup}."
                ));
            }
            return Err(format!(
                "Could not install {destination}. The upload is at {temporary}."
            ));
        }
        if had_original && client.remove_sd(&backup).map_err(recovery)? != SdStatus::Done {
            return Err(format!(
                "Uploaded {destination}. The previous copy remains at {backup}."
            ));
        }
        Ok(())
    }
}
