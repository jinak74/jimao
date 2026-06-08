use thiserror::Error;

#[derive(Debug, Error)]
pub enum AssetError {

    #[error("IO error reading asset file: {0}")]
    Io(#[from] std::io::Error),

    #[error("Asset exceeds {maximum}-byte read limit (observed {actual} bytes)")]
    ReadLimitExceeded { maximum: usize, actual: u64 },

    #[error("Invalid PAL file: expected {expected} bytes, got {actual}")]
    InvalidPalSize { expected: usize, actual: usize },

    #[error("Invalid SHP file header: {reason}")]
    InvalidShpHeader { reason: String },

    #[error("SHP frame index {index} out of range (file has {count} frames)")]
    ShpFrameOutOfRange { index: u16, count: u16 },

    #[error("Parse error in {format} file: {detail}")]
    ParseError { format: String, detail: String },

    #[error("Invalid MIX archive: {reason}")]
    InvalidMixHeader { reason: String },

    #[error("MIX decryption failed: {reason}")]
    MixDecryptionError { reason: String },

    #[error("Asset not found: {name}")]
    AssetNotFound { name: String },

    #[error("Invalid TMP file: {reason}")]
    InvalidTmpFile { reason: String },

    #[error("TMP tile index {index} out of range (template has {count} cells)")]
    TmpTileOutOfRange { index: usize, count: usize },

    #[error("Invalid VXL file: {reason}")]
    InvalidVxlFile { reason: String },

    #[error("Invalid HVA file: {reason}")]
    InvalidHvaFile { reason: String },

    #[error("Bink error: {reason}")]
    BinkError { reason: String },

    #[error("Bink frame index {index} out of range (file has {count} frames)")]
    BinkFrameOutOfRange { index: usize, count: usize },

    #[error("Bink audio error: {reason}")]
    BinkAudioError { reason: String },
}
