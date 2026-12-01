use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

// Aroma selects decompression from the version bytes, so raw transfers use 0.4.
// That format has a 12-byte header and no decompressed-size word.
pub(super) struct NativeUpload {
    stream: TcpStream,
    file: File,
    remaining: u64,
    arguments: Vec<u8>,
    buffer: Vec<u8>,
    sent: usize,
    finished: bool,
}

impl NativeUpload {
    pub(super) fn start(program: &Path, target: SocketAddr, timeout: Duration) -> io::Result<Self> {
        let file = File::open(program)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > u64::from(u32::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "program must be a nonempty regular file smaller than 4 GiB",
            ));
        }

        let name = program
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "program filename must be UTF-8",
                )
            })?;
        if name.contains('\0') || name.len() + 2 > 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "program filename exceeds WIILOAD's argument limit",
            ));
        }

        let mut arguments = name.as_bytes().to_vec();
        arguments.extend_from_slice(&[0, 0]);

        let mut header = b"HAXX\0\x04".to_vec();
        header.extend_from_slice(&(arguments.len() as u16).to_be_bytes());
        header.extend_from_slice(&(metadata.len() as u32).to_be_bytes());

        // Connect only for a real upload. The receiver must never be port-probed.
        let stream = TcpStream::connect_timeout(&target, timeout)?;
        stream.set_nonblocking(true)?;

        Ok(Self {
            stream,
            file,
            remaining: metadata.len(),
            arguments,
            buffer: header,
            sent: 0,
            finished: false,
        })
    }

    pub(super) fn poll(&mut self) -> io::Result<bool> {
        if self.finished {
            return Ok(true);
        }

        // Bound work so crash monitoring and cancellation keep making progress.
        for _ in 0..16 {
            if self.sent == self.buffer.len() {
                self.buffer.clear();
                self.sent = 0;

                if self.remaining > 0 {
                    self.buffer.resize(self.remaining.min(65536) as usize, 0);
                    self.file.read_exact(&mut self.buffer)?;
                    self.remaining -= self.buffer.len() as u64;
                } else if !self.arguments.is_empty() {
                    self.buffer = std::mem::take(&mut self.arguments);
                } else {
                    self.stream.shutdown(Shutdown::Write)?;
                    self.finished = true;
                    return Ok(true);
                }
            }

            match self.stream.write(&self.buffer[self.sent..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "upload connection closed",
                    ));
                }
                Ok(count) => self.sent += count,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }

        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    #[test]
    fn receiver_gets_exact_header_file_and_double_nul_filename() {
        let root = std::env::temp_dir().join(format!(
            "native-upload-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();

        let path = root.join("hello.wuhb");
        let body: Vec<u8> = (0..200_000).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &body).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let receiver = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).unwrap();
            bytes
        });

        let mut upload = NativeUpload::start(&path, address, Duration::from_secs(1)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);

        while !upload.poll().unwrap() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }

        assert!(upload.poll().unwrap());
        let bytes = receiver.join().unwrap();

        assert_eq!(&bytes[..8], b"HAXX\0\x04\0\x0c");
        assert_eq!(&bytes[8..12], &200_000u32.to_be_bytes());
        assert_eq!(&bytes[12..200_012], body);
        assert_eq!(&bytes[200_012..], b"hello.wuhb\0\0");
    }

    #[test]
    fn empty_program_is_rejected_before_connecting() {
        let path = std::env::temp_dir().join(format!(
            "native-upload-empty-{}-{}.wuhb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        drop(File::create_new(&path).unwrap());
        let result = NativeUpload::start(
            &path,
            "127.0.0.1:1".parse().unwrap(),
            Duration::from_millis(1),
        );
        std::fs::remove_file(path).unwrap();

        let error = result.err().expect("empty program must be rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
