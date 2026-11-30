//! Text files: their bytes as UTF-8 (plan 3.4). The host runs this itself: there is no
//! parser to attack.

/// `bytes` as UTF-8 with `\n` line ends and no byte-order mark: valid UTF-8, UTF-16 with
/// a byte-order mark, or Windows-1252 without control bytes. `None`: not text.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let _ = bytes;
    // Not built yet (ATTACH, step 4).
    None
}
