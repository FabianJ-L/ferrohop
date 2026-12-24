//! Reads levels from save files, exported files and raw level strings.
//!
//! Written from public format documentation (GD Programming docs, MIT).

mod codec;
mod hsv;
mod model;
mod objects;
mod plist;

pub use codec::{decode_level_string, decode_save, encode_level_string, encode_save};
pub use hsv::Hsv;
pub use model::{Color, Level, Object};
pub use objects::{Class, ObjectType, Part, Role, all_object_types, object_type};

use std::fmt;

#[derive(Debug)]
pub enum Error {
    Base64(base64::DecodeError),
    Decompress(std::io::Error),
    /// The data unpacks to more than [`MAX_DECODED`] bytes.
    TooLarge,
    Xml(String),
    UnknownFormat,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Base64(e) => write!(f, "invalid base64: {e}"),
            Self::Decompress(e) => write!(f, "cannot decompress: {e}"),
            Self::TooLarge => write!(f, "unpacks to more than {} MiB", MAX_DECODED >> 20),
            Self::Xml(e) => write!(f, "invalid XML: {e}"),
            Self::UnknownFormat => write!(f, "unknown file format"),
        }
    }
}

impl std::error::Error for Error {}

/// Upper bound for unpacked data. Levels come from strangers, so a small file
/// must not be able to fill the memory.
pub const MAX_DECODED: u64 = 1 << 30;

/// A level as found in a file, with its object data not parsed yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LevelEntry {
    pub name: String,
    pub creator: String,
    /// Number of the built-in song, starting at 0.
    pub song: u32,
    /// Number of the downloaded song, or 0 for a built-in one.
    pub custom_song: u32,
    /// Raw contents: either a plain or a compressed level string.
    pub data: String,
}

impl LevelEntry {
    pub fn parse(&self) -> Result<Level, Error> {
        Ok(Level::parse(&decode_level_string(&self.data)?))
    }
}

/// Finds all levels in a file, whatever supported format it has.
pub fn read_levels(bytes: &[u8]) -> Result<Vec<LevelEntry>, Error> {
    let bytes = bytes.trim_ascii();
    if bytes.starts_with(b"<") {
        return plist::levels(&String::from_utf8_lossy(bytes));
    }
    if codec::looks_like_save(bytes) {
        return plist::levels(&decode_save(bytes)?);
    }
    // Some files have leftover bytes behind a NUL that ends the text.
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let text = std::str::from_utf8(&bytes[..end]).map_err(|_| Error::UnknownFormat)?;
    if codec::looks_compressed(text) || text.contains(';') {
        return Ok(vec![LevelEntry { data: text.to_owned(), ..Default::default() }]);
    }
    Err(Error::UnknownFormat)
}
