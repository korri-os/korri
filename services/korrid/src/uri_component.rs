//! The codec of Korri's per-person and per-game folder and file names.
//! A low module: it imports nothing from Korri.

/// Exact `encodeURIComponent` semantics: `A-Z a-z 0-9 - _ . ! ~ * ' ( )`
/// pass through; every other byte of the UTF-8 encoding is `%XX` with
/// uppercase hexadecimal digits.
pub fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => encoded.push(byte as char),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}
