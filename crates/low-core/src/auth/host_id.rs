//! This computer's `ext_agent_host_id`: a JWK-thumbprint URI
//! (`urn:ietf:params:oauth:jwk-thumbprint:sha-256:<b64url>`) of a P-256 key made once and
//! kept in `<state>/auth/host-id` (0600). It is sent with every authorize request of every
//! slot on this host, is never deleted by sign-out, and is never an email or user id.

use crate::config::Paths;
use crate::secrets::Keys;

/// The host id, made and saved on first use. The private key is saved once as the named
/// secret `low-host-key`.
pub fn ensure(paths: &Paths, keys: &Keys) -> std::io::Result<String> {
    let _ = (paths, keys);
    Err(std::io::Error::other("not implemented"))
}
