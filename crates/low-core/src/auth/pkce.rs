//! Random values for a sign-in attempt and the PKCE (RFC 7636) challenge.

/// `bytes` random bytes from the system's secure generator, as unpadded base64url.
pub fn random_b64url(bytes: usize) -> String {
    let _ = bytes;
    unimplemented!("not implemented")
}

/// The S256 challenge for `verifier`: base64url(SHA-256(verifier)), unpadded.
pub fn challenge(verifier: &str) -> String {
    let _ = verifier;
    unimplemented!("not implemented")
}
