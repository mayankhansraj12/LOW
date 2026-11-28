//! This computer's `ext_agent_host_id`: a JWK-thumbprint URI
//! (`urn:ietf:params:oauth:jwk-thumbprint:sha-256:<b64url>`, RFC 9278) of a P-256 key made
//! once and kept in `<state>/auth/host-id` (0600). It is sent with every authorize request
//! of every slot on this host, is never deleted by sign-out, and is never an email or user
//! id. A new `LOW_HOME` is a new host.

use super::pkce::b64url;
use crate::config::Paths;
use crate::secrets::Keys;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The prefix of every host id LOW makes.
pub const PREFIX: &str = "urn:ietf:params:oauth:jwk-thumbprint:sha-256:";

/// `<state>/auth`, where the host id and the refresh locks live.
pub(crate) fn auth_dir(paths: &Paths) -> PathBuf {
    paths.state.join("auth")
}

/// `<state>/auth/host-id`.
pub fn path(paths: &Paths) -> PathBuf {
    auth_dir(paths).join("host-id")
}

/// The name the host's private key is saved under. `#` cannot occur in a provider id, so
/// it never meets an API key; the suffix keeps another `LOW_HOME`'s key apart.
pub(crate) fn key_name(paths: &Paths) -> String {
    format!("low#host-key@{}", super::record::home_tag(paths))
}

/// The RFC 7638 thumbprint URI of a P-256 public key (uncompressed point).
fn thumbprint_uri(public: &[u8]) -> String {
    let jwk = format!(
        r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
        b64url(&public[1..33]),
        b64url(&public[33..65])
    );
    let digest = ring::digest::digest(&ring::digest::SHA256, jwk.as_bytes());
    format!("{PREFIX}{}", b64url(digest.as_ref()))
}

fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let id = text.trim();
    (id.starts_with("urn:") || id.starts_with("did:key:")).then(|| id.to_string())
}

/// Create `dir` (and its parents), readable only by the user on Unix.
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// The host id, made and saved on first use. The private key is saved once as a named
/// secret (see [`key_name`]) and never read: OpenAI does not check possession today.
pub fn ensure(paths: &Paths, keys: &Keys) -> std::io::Result<String> {
    let file = path(paths);
    if let Some(id) = read(&file) {
        return Ok(id);
    }
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
        .map_err(|_| std::io::Error::other("could not make the host key"))?;
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
        .map_err(|_| std::io::Error::other("could not read the host key"))?;
    let id = thumbprint_uri(pair.public_key().as_ref());

    // Written to a private file, then linked into place: two processes making one at the
    // same time agree on whichever was linked first.
    private_dir(&auth_dir(paths))?;
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(format!("{id}\n").as_bytes())?;
        f.sync_all()?;
    }
    let linked = std::fs::hard_link(&tmp, &file);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => {
            if let Err(e) = keys.secret_set(&key_name(paths), &b64url(pkcs8.as_ref())) {
                tracing::warn!("could not save this computer's sign-in key: {e}");
            }
            Ok(id)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            read(&file).ok_or_else(|| std::io::Error::other("the saved host id cannot be read"))
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryKeyStore;
    use std::sync::Arc;

    fn home(tag: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-hostid-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        (
            home,
            Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None),
        )
    }

    #[test]
    fn the_thumbprint_follows_rfc_7638() {
        // RFC 7638 hashes the members in lexical order with no spaces; check one by hand.
        let mut point = vec![4u8];
        point.extend([1u8; 32]);
        point.extend([2u8; 32]);
        let x = b64url(&[1u8; 32]);
        let y = b64url(&[2u8; 32]);
        let jwk = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
        let want = b64url(ring::digest::digest(&ring::digest::SHA256, jwk.as_bytes()).as_ref());
        assert_eq!(thumbprint_uri(&point), format!("{PREFIX}{want}"));
    }

    #[test]
    fn a_host_id_is_made_once_kept_private_and_reused() {
        let (dir, paths) = home("once");
        let chain = Arc::new(MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(chain.clone()));
        let id = ensure(&paths, &keys).unwrap();
        assert!(id.starts_with(PREFIX), "{id}");
        assert_eq!(id.len(), PREFIX.len() + 43, "a SHA-256 in base64url");
        assert_eq!(ensure(&paths, &keys).unwrap(), id, "stable");
        assert_eq!(
            ensure(&paths, &Keys::with_store(&paths, None)).unwrap(),
            id,
            "the file decides, not the keychain"
        );
        assert!(chain.saved(&key_name(&paths)).is_some(), "the key is kept");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path(&paths))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Another LOW_HOME is another host.
        let (dir2, other) = home("other");
        assert_ne!(ensure(&other, &Keys::with_store(&other, None)).unwrap(), id);
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
    }
}
