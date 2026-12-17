//! Verify Oracle's detached signature before extracting a MySQL ZIP.

use pgp::{
    composed::{Deserializable, DetachedSignature, SignedPublicKey},
    crypto::hash::HashAlgorithm,
    packet::SignatureType,
    types::{KeyDetails, Timestamp},
};
use std::{fs::File, io::BufReader, path::Path};

// https://repo.mysql.com/RPM-GPG-KEY-mysql-2025
// https://dev.mysql.com/doc/refman/26.10/en/checking-gpg-signature.html
// A new signing key requires an app update and independent fingerprint review.
const RELEASE_KEY: &str = include_str!("../keys/mysql.asc");
const FINGERPRINT: &str = "BCA43417C3B485DD128EC6D4B7B3B788A8D3785C";
const KEY_ERROR: &str = "Invalid MySQL release key. Update LiteAMP before retrying.";

fn release_key() -> Result<SignedPublicKey, String> {
    let (key, _) = SignedPublicKey::from_string(RELEASE_KEY).map_err(|_| KEY_ERROR)?;
    if format!("{:X}", key.fingerprint()) != FINGERPRINT
        || !key.details.revocation_signatures.is_empty()
        || key.verify_bindings().is_err()
    {
        return Err(KEY_ERROR.into());
    }
    Ok(key)
}

pub fn verify(archive: &Path, signature: &[u8]) -> Result<(), String> {
    if signature.len() > 16 * 1024 || !signature.starts_with(b"-----BEGIN PGP SIGNATURE-----") {
        return Err("Invalid MySQL signature file.".into());
    }
    let (detached, _) = DetachedSignature::from_armor_single(signature)
        .map_err(|_| "Could not read the MySQL signature.")?;
    let sig = detached.signature;
    if sig.typ() != Some(SignatureType::Binary)
        || !matches!(
            sig.hash_alg(),
            Some(HashAlgorithm::Sha256 | HashAlgorithm::Sha384 | HashAlgorithm::Sha512)
        )
    {
        return Err("Unsupported MySQL signature type or digest.".into());
    }

    let key = release_key()?;
    let now = Timestamp::now().as_secs();
    let issued = key.created_at().as_secs();
    let lifetime = key
        .details
        .users
        .iter()
        .flat_map(|u| &u.signatures)
        .max_by_key(|s| s.created())
        .and_then(|s| s.key_expiration_time()?.as_secs())
        .ok_or(KEY_ERROR)?;
    if now >= issued.saturating_add(lifetime) {
        return Err("MySQL's signing key has expired. Update LiteAMP before retrying.".into());
    }
    let signed = sig.created().ok_or("Undated MySQL signature.")?.as_secs();
    if signed < issued
        || signed > now
        || sig
            .signature_expiration_time()
            .and_then(|t| t.as_secs())
            .is_some_and(|age| now >= signed.saturating_add(age))
    {
        return Err(
            "MySQL signature is outside its validity period. Check the system clock.".into(),
        );
    }
    // Verify the binary packet against the embedded primary key. Stream the ZIP
    // directly to the verifier, keeping memory usage independent of archive size.
    let file = File::open(archive).map_err(|e| format!("Cannot open the MySQL download. {e}"))?;
    sig.verify(&key.primary_key, BufReader::with_capacity(128 * 1024, file))
        .map_err(|_| {
            "MySQL signature verification failed. The download cannot be installed.".into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_pinned_key_and_rejects_missing_signatures() {
        release_key().unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(verify(file.path(), b"").is_err());
        assert!(verify(file.path(), RELEASE_KEY.as_bytes()).is_err());
        assert!(verify(file.path(), b"-----BEGIN PGP SIGNATURE-----").is_err());
    }

    #[test]
    fn verify_vendor_zip_and_reject_different_content() {
        let Some(archive) = std::env::var_os("LITEAMP_MYSQL_ZIP") else {
            return;
        };
        let mut detached = archive.clone();
        detached.push(".asc");
        let signature = std::fs::read(detached).unwrap();
        verify(Path::new(&archive), &signature).unwrap();
        let other = tempfile::NamedTempFile::new().unwrap();
        assert!(verify(other.path(), &signature).is_err());
    }
}
