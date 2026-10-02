use std::borrow::Cow;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use super::GameSnapshotHeader;
use crate::util::save_codec;

const COMPRESSED_MARKER: &[u8; 7] = b"JIMZL1\0";

const COMPRESSION_LEVEL: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageMode {

    Plain,

    Zlib,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("save header does not decode: {0}")]
    Header(#[from] save_codec::Error),
    #[error("compressed save body: {0}")]
    Body(#[from] std::io::Error),
    #[error("compressed save has no body length")]
    MissingLength,
    #[error("compressed save body length: declared {declared}, decoded {decoded}")]
    LengthMismatch { declared: u64, decoded: usize },
}

pub fn encode(bytes: &[u8], mode: StorageMode) -> Result<Vec<u8>, Error> {
    match mode {
        StorageMode::Plain => Ok(bytes.to_vec()),
        StorageMode::Zlib => {
            let (_, body) = save_codec::deserialize_with_remainder::<GameSnapshotHeader>(bytes)?;
            let header_len = bytes.len() - body.len();
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(COMPRESSION_LEVEL));
            encoder.write_all(body)?;
            let compressed = encoder.finish()?;
            let mut out = Vec::with_capacity(
                header_len + COMPRESSED_MARKER.len() + size_of::<u64>() + compressed.len(),
            );
            out.extend_from_slice(&bytes[..header_len]);
            out.extend_from_slice(COMPRESSED_MARKER);
            out.extend_from_slice(&(body.len() as u64).to_le_bytes());
            out.extend_from_slice(&compressed);
            Ok(out)
        }
    }
}

pub fn decode(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    decode_storage(Cow::Borrowed(bytes))
}

pub fn decode_owned(bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    decode_storage(Cow::Owned(bytes))
}

fn decode_storage(bytes: Cow<'_, [u8]>) -> Result<Vec<u8>, Error> {
    let Ok((_, rest)) = save_codec::deserialize_with_remainder::<GameSnapshotHeader>(&bytes) else {
        return Ok(bytes.into_owned());
    };
    if !rest.starts_with(COMPRESSED_MARKER) {
        return Ok(bytes.into_owned());
    }
    let header_len = bytes.len() - rest.len();
    let mut cursor = &rest[COMPRESSED_MARKER.len()..];
    let length: [u8; 8] = cursor
        .get(..size_of::<u64>())
        .and_then(|head| head.try_into().ok())
        .ok_or(Error::MissingLength)?;
    cursor = &cursor[size_of::<u64>()..];
    let declared = u64::from_le_bytes(length);
    let mut out = Vec::new();
    if let Ok(decoded_len) = usize::try_from(declared) {
        let _ = out.try_reserve(header_len.saturating_add(decoded_len));
    }
    out.extend_from_slice(&bytes[..header_len]);
    let header_written = out.len();
    let mut decoder = ZlibDecoder::new(cursor);
    decoder.read_to_end(&mut out)?;
    let decoded = out.len() - header_written;
    if decoded as u64 != declared {
        return Err(Error::LengthMismatch { declared, decoded });
    }
    Ok(out)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::{COMPRESSED_MARKER, StorageMode, decode, decode_owned, encode};
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::Simulation;

    fn snapshot() -> Vec<u8> {
        GameSnapshot::save_validated(&Simulation::new(), 11, 22, "storage round trip", 7)
    }

    #[test]
    fn plain_storage_is_byte_identical() {
        let bytes = snapshot();
        assert_eq!(encode(&bytes, StorageMode::Plain).unwrap(), bytes);
        assert_eq!(decode(&bytes).unwrap(), bytes);
    }

    #[test]
    fn owned_plain_storage_keeps_its_allocation() {
        let bytes = snapshot();
        let original = bytes.as_ptr();
        let length = bytes.len();

        let decoded = decode_owned(bytes).unwrap();

        assert_eq!(decoded.as_ptr(), original);
        assert_eq!(decoded.len(), length);
    }

    #[test]
    fn compression_round_trips_every_byte() {
        let bytes = snapshot();
        let stored = encode(&bytes, StorageMode::Zlib).unwrap();
        assert_ne!(stored, bytes);
        assert_eq!(decode(&stored).unwrap(), bytes);
    }

    #[test]
    fn both_storage_forms_decode_to_the_same_snapshot() {
        let bytes = snapshot();
        let plain = encode(&bytes, StorageMode::Plain).unwrap();
        let compressed = encode(&bytes, StorageMode::Zlib).unwrap();
        assert_eq!(decode(&plain).unwrap(), decode(&compressed).unwrap());
        let header = GameSnapshot::read_header(&bytes).unwrap();
        assert_eq!(
            GameSnapshot::read_header(&plain).unwrap().description,
            header.description
        );
        assert_eq!(
            GameSnapshot::read_header(&compressed).unwrap().description,
            header.description
        );
    }

    #[test]
    fn compressed_save_keeps_its_header_readable_without_decoding() {
        let bytes = snapshot();
        let stored = encode(&bytes, StorageMode::Zlib).unwrap();

        let mut prefix = Vec::new();
        let mut next = 64;
        loop {
            prefix
                .extend_from_slice(&stored[prefix.len()..(prefix.len() + next).min(stored.len())]);
            match GameSnapshot::read_metadata(&prefix) {
                Ok(header) => {
                    let original = GameSnapshot::read_metadata(&bytes).unwrap();
                    assert_eq!(header.description, original.description);
                    assert_eq!(header.tick, original.tick);
                    assert_eq!(header.map_hash, original.map_hash);
                    break;
                }
                Err(crate::sim::snapshot::SnapshotError::DeserializeFailed(
                    crate::util::save_codec::Error::UnexpectedEnd,
                )) if prefix.len() < stored.len() => next = prefix.len(),
                Err(error) => panic!("stored header must stay readable: {error}"),
            }
        }
    }

    #[test]
    fn compression_shrinks_a_repeated_body() {

        let bytes = GameSnapshot::save_validated(
            &Simulation::new(),
            11,
            22,
            &"storage compression test ".repeat(40),
            7,
        );
        let stored = encode(&bytes, StorageMode::Zlib).unwrap();
        assert!(stored.len() < bytes.len() / 2);
    }

    #[test]
    fn foreign_bytes_pass_through() {
        for bytes in [b"not a save".as_slice(), b"", &[0xFF; 64]] {
            assert_eq!(decode(bytes).unwrap(), bytes);
        }
    }

    #[test]
    fn corrupt_compressed_body_is_refused() {
        let bytes = snapshot();
        let mut stored = encode(&bytes, StorageMode::Zlib).unwrap();

        let marker_at = stored
            .windows(COMPRESSED_MARKER.len())
            .position(|window| window == COMPRESSED_MARKER)
            .unwrap();
        let length_at = marker_at + COMPRESSED_MARKER.len();
        stored[length_at] ^= 0xFF;
        assert!(decode(&stored).is_err());
    }
}
