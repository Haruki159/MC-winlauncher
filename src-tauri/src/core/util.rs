use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sha1::{Digest, Sha1};
use sha2::Sha256;

/// Smallest amount of memory an instance is allowed to request.
pub const MIN_MEMORY_MB: u32 = 512;

/// Current wall-clock time as milliseconds since the Unix epoch.
/// Timestamps are stored as plain numbers so the JSON stays dependency-free
/// and is directly consumable by `Date` in the frontend.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// Lowercase hexadecimal encoding of a byte slice.
pub fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha1::digest(bytes))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

/// Streaming SHA-1 of a file on disk (blocking I/O; call from `spawn_blocking`
/// or a blocking worker when used inside async code).
pub fn sha1_file_hex(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

pub fn sha256_file_hex(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Case-insensitive checksum comparison helper.
pub fn checksum_matches(actual: &str, expected: &str) -> bool {
    actual.eq_ignore_ascii_case(expected.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_ms_is_a_recent_epoch_millisecond_value() {
        // 2020-01-01T00:00:00Z in milliseconds.
        assert!(now_ms() > 1_577_836_800_000);
    }

    #[test]
    fn known_digests_match_reference_values() {
        // sha1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        // sha256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn file_digests_match_in_memory_digests() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("payload.bin");
        let payload = vec![0x5au8; 200_000];
        std::fs::write(&path, &payload).expect("write");

        assert_eq!(sha1_file_hex(&path).expect("sha1"), sha1_hex(&payload));
        assert_eq!(
            sha256_file_hex(&path).expect("sha256"),
            sha256_hex(&payload)
        );
        assert!(checksum_matches(
            &sha1_hex(&payload).to_uppercase(),
            &sha1_hex(&payload)
        ));
    }
}
