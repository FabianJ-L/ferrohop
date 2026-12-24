use std::io::{Read, Write};

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use flate2::Compression;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::GzEncoder;

use crate::{Error, MAX_DECODED};

const SAVE_KEY: u8 = 11;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// Base64 of a gzip header ("H4sI") or a zlib header ("eJ", "eN", "eA").
pub(crate) fn looks_compressed(text: &str) -> bool {
    ["H4sI", "eJ", "eN", "eA"].iter().any(|p| text.starts_with(p))
}

pub(crate) fn looks_like_save(bytes: &[u8]) -> bool {
    bytes.len() > 4 && bytes[..4].iter().map(|b| b ^ SAVE_KEY).eq(*b"H4sI")
}

/// Unpacks a level string. Plain level strings are returned unchanged.
pub fn decode_level_string(data: &str) -> Result<String, Error> {
    let data = data.trim();
    if !looks_compressed(data) {
        return Ok(data.to_owned());
    }
    unpack(data.as_bytes().to_vec(), MAX_DECODED)
}

pub fn encode_level_string(level: &str) -> String {
    pack(level)
}

/// Unpacks a Windows save file (also used under Proton) into its XML text.
pub fn decode_save(bytes: &[u8]) -> Result<String, Error> {
    unpack(bytes.iter().map(|b| b ^ SAVE_KEY).collect(), MAX_DECODED)
}

pub fn encode_save(xml: &str) -> Vec<u8> {
    pack(xml).bytes().map(|b| b ^ SAVE_KEY).collect()
}

fn unpack(mut encoded: Vec<u8>, limit: u64) -> Result<String, Error> {
    // Files may end in NUL padding, and some tools use the standard alphabet.
    while encoded.last().is_some_and(|b| *b == 0 || b.is_ascii_whitespace()) {
        encoded.pop();
    }
    for b in &mut encoded {
        match *b {
            b'+' => *b = b'-',
            b'/' => *b = b'_',
            _ => {}
        }
    }
    let packed = BASE64.decode(&encoded).map_err(Error::Base64)?;

    let mut out = Vec::new();
    let result = if packed.starts_with(&[0x1f, 0x8b]) {
        GzDecoder::new(&packed[..]).take(limit + 1).read_to_end(&mut out)
    } else {
        ZlibDecoder::new(&packed[..]).take(limit + 1).read_to_end(&mut out)
    };
    result.map_err(Error::Decompress)?;
    if out.len() as u64 > limit {
        return Err(Error::TooLarge);
    }
    Ok(String::from_utf8(out)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

fn pack(text: &str) -> String {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(text.as_bytes()).expect("writing to a Vec cannot fail");
    BASE64.encode(gz.finish().expect("writing to a Vec cannot fail"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_the_size_limit() {
        let packed = pack(&"0".repeat(5000)).into_bytes();
        assert!(matches!(unpack(packed.clone(), 4999), Err(Error::TooLarge)));
        assert_eq!(unpack(packed, 5000).unwrap().len(), 5000);
    }

    #[test]
    fn accepts_nul_padding_and_missing_equals_signs() {
        let mut packed = pack("abc;").trim_end_matches('=').as_bytes().to_vec();
        packed.extend([0, 0]);
        assert_eq!(unpack(packed, 100).unwrap(), "abc;");
    }
}
