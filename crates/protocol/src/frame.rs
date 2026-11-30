use std::io::{Read, Write};

use crate::error::Error;

pub const MAGIC: u16 = 0x5744;
pub const VERSION: u8 = 1;
pub const HEADER_LEN: usize = 8;
pub const MAX_PAYLOAD: u32 = 0x10010;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub kind: u8,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(kind: u8, payload: Vec<u8>) -> Self {
        Frame { kind, payload }
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let length =
            u32::try_from(self.payload.len()).map_err(|_| Error::PayloadTooLarge(u32::MAX))?;
        if length > MAX_PAYLOAD {
            return Err(Error::PayloadTooLarge(length));
        }

        let mut bytes = Vec::with_capacity(HEADER_LEN + self.payload.len());
        bytes.extend_from_slice(&MAGIC.to_be_bytes());
        bytes.push(VERSION);
        bytes.push(self.kind);
        bytes.extend_from_slice(&length.to_be_bytes());
        bytes.extend_from_slice(&self.payload);
        Ok(bytes)
    }

    pub fn write_to(&self, writer: &mut impl Write) -> Result<(), Error> {
        writer.write_all(&self.encode()?)?;
        writer.flush()?;
        Ok(())
    }

    pub fn read_from(reader: &mut impl Read) -> Result<Frame, Error> {
        let mut header = [0u8; HEADER_LEN];
        reader.read_exact(&mut header)?;
        let magic = u16::from_be_bytes([header[0], header[1]]);
        if magic != MAGIC {
            return Err(Error::BadMagic(magic));
        }

        if header[2] != VERSION {
            return Err(Error::BadVersion(header[2]));
        }

        let length = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
        if length > MAX_PAYLOAD {
            return Err(Error::PayloadTooLarge(length));
        }

        let mut payload = vec![0u8; length as usize];
        reader.read_exact(&mut payload)?;
        Ok(Frame {
            kind: header[3],
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn encodes_header_big_endian() {
        let frame = Frame::new(0x82, vec![1, 2, 3]);
        assert_eq!(
            frame.encode().unwrap(),
            [0x57, 0x44, 1, 0x82, 0, 0, 0, 3, 1, 2, 3]
        );
    }

    #[test]
    fn round_trips() {
        let frame = Frame::new(0x83, (0..=255).collect());
        let bytes = frame.encode().unwrap();
        assert_eq!(Frame::read_from(&mut bytes.as_slice()).unwrap(), frame);
    }

    #[test]
    fn accepts_the_largest_payload() {
        let frame = Frame::new(0x82, vec![0; MAX_PAYLOAD as usize]);
        let bytes = frame.encode().unwrap();
        assert_eq!(Frame::read_from(&mut bytes.as_slice()).unwrap(), frame);
    }

    #[test]
    fn refuses_to_encode_a_larger_payload() {
        let frame = Frame::new(0x82, vec![0; MAX_PAYLOAD as usize + 1]);
        assert!(matches!(
            frame.encode(),
            Err(Error::PayloadTooLarge(0x10011))
        ));
    }

    #[test]
    fn rejects_bad_magic() {
        let bytes = [0x57, 0x45, 1, 1, 0, 0, 0, 0];
        assert!(matches!(
            Frame::read_from(&mut bytes.as_slice()),
            Err(Error::BadMagic(0x5745))
        ));
    }

    #[test]
    fn rejects_bad_version() {
        let bytes = [0x57, 0x44, 2, 1, 0, 0, 0, 0];
        assert!(matches!(
            Frame::read_from(&mut bytes.as_slice()),
            Err(Error::BadVersion(2))
        ));
    }

    #[test]
    fn rejects_oversize_length_before_reading_it() {
        let bytes = [0x57, 0x44, 1, 1, 0, 1, 0, 0x11];
        assert!(matches!(
            Frame::read_from(&mut bytes.as_slice()),
            Err(Error::PayloadTooLarge(0x10011))
        ));
    }

    #[test]
    fn short_header_is_an_end_of_file() {
        let bytes = [0x57, 0x44, 1];
        match Frame::read_from(&mut bytes.as_slice()) {
            Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::UnexpectedEof),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn short_payload_is_an_end_of_file() {
        let bytes = [0x57, 0x44, 1, 1, 0, 0, 0, 4, 9, 9];
        match Frame::read_from(&mut bytes.as_slice()) {
            Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::UnexpectedEof),
            other => panic!("{other:?}"),
        }
    }
}
