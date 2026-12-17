//! The CA signing key stays in the user's credential vault. Apache receives
//! only the short-lived leaf key. An explicit, fingerprint-bound action is
//! required to add or remove trust. No arbitrary file can be imported here.
use crate::{
    config::{private_dir, write_atomic},
    domains,
    router::validate_hosts,
    Manager, Project,
};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};
use time::{Duration, OffsetDateTime};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityInfo {
    pub trusted: bool,
    pub fingerprint: String,
    pub certificate: String,
    pub mapped: bool,
    pub domain_ready: bool,
    pub hint: String,
}
#[derive(Serialize, Deserialize)]
struct Authority {
    key: String,
    cert: String,
}
pub(crate) struct SiteCertificate {
    pub cert: PathBuf,
    pub key: PathBuf,
}

fn error(e: impl std::fmt::Display) -> String {
    format!("Local HTTPS setup failed. {e}")
}
fn digest(bytes: &[u8]) -> String {
    format!("{:X}", Sha256::digest(bytes))
}
fn root_path(home: &Path) -> PathBuf {
    home.join("certs/LiteAMP-CA.crt")
}

pub(crate) fn entry(home: &Path) -> Result<keyring::Entry, String> {
    let id = digest(home.as_os_str().as_encoded_bytes());
    keyring::Entry::new("dev.liteamp.desktop", &format!("tls-{}", &id[..24])).map_err(error)
}
fn cert_params(name: &str, sans: Vec<String>, days: i64) -> Result<CertificateParams, String> {
    let mut p = CertificateParams::new(sans).map_err(error)?;
    let now = OffsetDateTime::now_utc();
    p.not_before = now - Duration::minutes(10);
    p.not_after = now + Duration::days(days);
    p.distinguished_name = DistinguishedName::new();
    p.distinguished_name.push(DnType::CommonName, name);
    Ok(p)
}
impl Authority {
    fn new() -> Result<Self, String> {
        let key = KeyPair::generate().map_err(error)?;
        let name = format!(
            "LiteAMP Local CA {}",
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        );
        let mut params = cert_params(&name, vec![], 3650)?;
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let cert = params.self_signed(&key).map_err(error)?.pem();
        Ok(Self {
            cert,
            key: key.serialize_pem(),
        })
    }
    fn load(home: &Path) -> Result<Self, String> {
        let file = root_path(home);
        let secret = entry(home)?;
        let ca=match secret.get_password(){
            Ok(payload)=>serde_json::from_str::<Self>(&payload).map_err(|_|"The stored local certificate is invalid.")?,
            Err(keyring::Error::NoEntry) if !file.try_exists().map_err(error)?=>{
                let ca=Self::new()?;
                let payload=serde_json::to_string(&ca).map_err(error)?;
                secret.set_password(&payload).map_err(error)?;
                if secret.get_password().map_err(error)?!=payload{return Err("Unable to verify the local CA in the credential store.".into())}
                ca
            }
            Err(keyring::Error::NoEntry)=>return Err("The signing key is missing. Restore your OS credential store before using this CA.".into()),
            Err(e)=>return Err(error(e)),
        };
        if fs::read_to_string(&file).ok().as_ref() != Some(&ca.cert) {
            private_dir(file.parent().unwrap())?;
            write_atomic(&file, ca.cert.as_bytes())?;
        }
        Ok(ca)
    }
    fn der(&self) -> Result<Vec<u8>, String> {
        Ok(pem::parse(&self.cert).map_err(error)?.into_contents())
    }
    fn issue(
        &self,
        host: &str,
        aliases: &[String],
        wildcard: bool,
        work: &Path,
    ) -> Result<SiteCertificate, String> {
        validate_hosts(host, aliases, wildcard)?;
        let key = KeyPair::from_pem(&self.key).map_err(error)?;
        let issuer = Issuer::from_ca_cert_pem(&self.cert, key).map_err(error)?;
        let leaf = KeyPair::generate().map_err(error)?;
        let name = if host.len() > 64 {
            "LiteAMP development site"
        } else {
            host
        };
        let mut names = vec![host.to_owned()];
        names.extend_from_slice(aliases);
        if wildcard {
            names.push(format!("*.{host}"));
        }
        let mut params = cert_params(name, names, 30)?;
        params.is_ca = IsCa::ExplicitNoCa;
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.use_authority_key_identifier_extension = true;
        let signed = params.signed_by(&leaf, &issuer).map_err(error)?;
        private_dir(work)?;
        let cert = work.join("site.crt");
        let key = work.join("site.key");
        write_atomic(&key, leaf.serialize_pem().as_bytes())?;
        write_atomic(&cert, signed.pem().as_bytes())?;
        Ok(SiteCertificate { cert, key })
    }
}

pub(crate) fn issue(
    home: &Path,
    project: &Project,
    work: &Path,
) -> Result<SiteCertificate, String> {
    Authority::load(home)?.issue(project.hostname(), &project.aliases, project.wildcard, work)
}

#[cfg(test)]
pub(crate) fn test_certificate(
    host: &str,
    aliases: &[String],
    wildcard: bool,
    work: &Path,
) -> (SiteCertificate, PathBuf) {
    // Exercise the real issuance path without touching OS trust or credentials.
    let ca = Authority::new().unwrap();
    let site = ca.issue(host, aliases, wildcard, work).unwrap();
    let path = work.join("issuer.crt");
    fs::write(&path, ca.cert).unwrap();
    (site, path)
}

impl Manager {
    pub(crate) fn web_setup(&self) -> Option<String> {
        self.project_web_setup(self.cfg.current())
    }

    pub(crate) fn project_web_setup(&self, p: &crate::Project) -> Option<String> {
        match domains::mapping(&p.host) {
            Ok(mapping) if !mapping.ready => {
                return Some(format!(
                    "Connect {} in Settings before opening this site.",
                    p.host
                ))
            }
            Err(e) => return Some(e),
            _ => {}
        }
        if p.https {
            let ca = root_path(&self.home);
            let ok = fs::read(&ca)
                .ok()
                .and_then(|data| pem::parse(&data).ok())
                .is_some_and(|pem| platform::trust(pem.contents(), &ca, None).unwrap_or(false));
            if !ok {
                return Some(
                    "Trust LiteAMP’s local certificate in Settings before opening HTTPS.".into(),
                );
            }
        }
        None
    }
    pub fn security_info(&self) -> Result<SecurityInfo, String> {
        let record = domains::mapping(&self.cfg.current().host)?;
        let path = root_path(&self.home);
        let ca = Authority::load(&self.home)?;
        let der = ca.der()?;
        let trusted = platform::trust(&der, &path, None)?;
        Ok(SecurityInfo {
            trusted,
            fingerprint: digest(&der),
            certificate: path.to_string_lossy().into_owned(),
            mapped: record.owned,
            domain_ready: record.ready,
            hint: platform::HINT.into(),
        })
    }
    pub fn trust_authority(
        &mut self,
        trust: bool,
        fingerprint: &str,
    ) -> Result<SecurityInfo, String> {
        let ca = Authority::load(&self.home)?;
        let der = ca.der()?;
        if digest(&der) != fingerprint {
            return Err("The local CA changed. Reload the certificate details and retry.".into());
        }
        let current = platform::trust(&der, &root_path(&self.home), Some(trust))?;
        if current != trust {
            return Err(
                "Certificate trust was not changed. Check the system prompt and try again.".into(),
            );
        }
        self.record(
            "LiteAMP",
            if trust {
                "Local HTTPS trust enabled."
            } else {
                "Local HTTPS trust removed."
            },
        );
        self.security_info()
    }
    pub fn map_domain(&mut self, add: bool, id: &str) -> Result<SecurityInfo, String> {
        if self.cfg.selected != id {
            return Err("The active project changed. Reopen Settings.".into());
        }
        let host = &self.cfg.current().host;
        domains::change(host, add)?;
        self.record(
            "LiteAMP",
            format!("{} {host}.", if add { "Connected" } else { "Disconnected" }),
        );
        self.security_info()
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::Security::Cryptography::*;
    pub const HINT:&str="Trust applies to your Windows account. Restart open browsers after changing trust. Browsers using a separate certificate store may need the public certificate imported separately.";
    pub fn trust(der: &[u8], _path: &Path, change: Option<bool>) -> Result<bool, String> {
        // Only the current user's ROOT store is accessed, read-only for status checks.
        unsafe {
            let flags = CERT_SYSTEM_STORE_CURRENT_USER
                | CERT_STORE_OPEN_EXISTING_FLAG
                | if change.is_none() {
                    CERT_STORE_READONLY_FLAG
                } else {
                    0
                };
            let store = CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                0,
                0,
                flags,
                windows_sys::core::w!("ROOT").cast(),
            );
            if store.is_null() {
                return Err(error(std::io::Error::last_os_error()));
            }
            let result = operate(store, der, change);
            CertCloseStore(store, 0);
            result
        }
    }
    // The store owns the enumerated contexts until the next enumeration.
    // A matched context is released exactly once, including on deletion.
    unsafe fn operate(store: HCERTSTORE, der: &[u8], change: Option<bool>) -> Result<bool, String> {
        unsafe {
            let mut ctx = CertEnumCertificatesInStore(store, ptr::null());
            while !ctx.is_null() {
                if (*ctx).cbCertEncoded as usize == der.len()
                    && std::slice::from_raw_parts((*ctx).pbCertEncoded, der.len()) == der
                {
                    break;
                }
                ctx = CertEnumCertificatesInStore(store, ctx);
            }
            let found = !ctx.is_null();
            let changed = match (change, found) {
                (Some(true), false) => {
                    CertAddEncodedCertificateToStore(
                        store,
                        X509_ASN_ENCODING,
                        der.as_ptr(),
                        der.len() as u32,
                        CERT_STORE_ADD_NEW,
                        ptr::null_mut(),
                    ) != 0
                }
                (Some(false), true) => CertDeleteCertificateFromStore(ctx) != 0,
                _ => {
                    if found {
                        CertFreeCertificateContext(ctx);
                    }
                    true
                }
            };
            if !changed {
                return Err(error(std::io::Error::last_os_error()));
            }
            if change.is_some() {
                operate(store, der, None)
            } else {
                Ok(found)
            }
        }
    }
    #[test]
    fn disposable_store_changes_only_the_exact_selected_certificate() {
        let own = Authority::new().unwrap().der().unwrap();
        let other = Authority::new().unwrap().der().unwrap();
        // A private in-memory store never participates in system trust.
        unsafe {
            let store = CertOpenStore(
                CERT_STORE_PROV_MEMORY,
                0,
                0,
                CERT_STORE_CREATE_NEW_FLAG,
                ptr::null(),
            );
            assert!(!store.is_null());
            assert!(!operate(store, &own, None).unwrap());
            assert!(operate(store, &own, Some(true)).unwrap());
            assert!(operate(store, &own, Some(true)).unwrap());
            assert!(operate(store, &other, Some(true)).unwrap());
            assert!(!operate(store, &own, Some(false)).unwrap());
            assert!(!operate(store, &own, None).unwrap());
            assert!(operate(store, &other, None).unwrap());
            assert_ne!(CertCloseStore(store, CERT_CLOSE_STORE_CHECK_FLAG), 0);
        }
    }
}
#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::process::Command;
    pub const HINT:&str="Trust uses your macOS login keychain for SSL. Confirm the Keychain prompt, then restart the browser.";
    pub fn trust(der: &[u8], path: &Path, change: Option<bool>) -> Result<bool, String> {
        let keychain = PathBuf::from(std::env::var_os("HOME").ok_or("Missing home directory.")?)
            .join("Library/Keychains/login.keychain-db");
        let security = || Command::new("/usr/bin/security");
        if let Some(add) = change {
            let mut command = security();
            if add {
                command
                    .args(["add-trusted-cert", "-r", "trustRoot", "-p", "ssl", "-k"])
                    .arg(&keychain);
            } else {
                command.arg("remove-trusted-cert");
            }
            if !command.arg(path).status().map_err(error)?.success() {
                return Err("Keychain trust change was cancelled or denied.".into());
            }
            if !add {
                let _ = security()
                    .args(["delete-certificate", "-Z", &digest(der)])
                    .arg(&keychain)
                    .status();
            }
        }
        Ok(security()
            .args(["verify-cert", "-p", "basic", "-L", "-c"])
            .arg(path)
            .output()
            .map_err(error)?
            .status
            .success())
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::process::Command;
    pub const HINT:&str="Trust applies to your Chromium NSS database and requires certutil (libnss3-tools). Restart the browser. For Firefox or another trust store, import this public CA separately.";
    pub fn trust(der: &[u8], path: &Path, change: Option<bool>) -> Result<bool, String> {
        let user = PathBuf::from(std::env::var_os("HOME").ok_or("Missing home directory.")?);
        let mut db = user.join(".pki/nssdb");
        if !db.join("cert9.db").is_file() && user.join(".local/share/pki/nssdb/cert9.db").is_file()
        {
            db = user.join(".local/share/pki/nssdb")
        }
        let nickname = format!("LiteAMP-{}", &digest(der)[..16]);
        if !Path::new("/usr/bin/certutil").is_file() || !db.join("cert9.db").is_file() {
            return if change.is_none() {
                Ok(false)
            } else {
                Err("Install NSS certutil and launch Chromium once to create a user certificate database.".into())
            };
        }
        let run = |args: &[&str]| {
            Command::new("/usr/bin/certutil")
                .arg("-d")
                .arg(format!("sql:{}", db.display()))
                .args(args)
                .args(["-n", &nickname])
                .output()
                .map_err(error)
        };
        let previous = run(&["-L", "-r"])?;
        let found = previous.status.success() && previous.stdout == der;
        if previous.status.success() && !found {
            return Err("Another certificate already occupies the LiteAMP nickname.".into());
        }
        if let Some(add) = change {
            if found != add {
                let out = if add {
                    run(&[
                        "-A",
                        "-a",
                        "-t",
                        "C,,",
                        "-i",
                        path.to_str().ok_or("Invalid certificate path.")?,
                    ])?
                } else {
                    run(&["-D"])?
                };
                if !out.status.success() {
                    return Err("Unable to update the Chromium certificate database. Close the browser and retry.".into());
                }
            }
            return trust(der, path, None);
        }
        Ok(found)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leaf_keys_rotate_without_exporting_the_ca_key() {
        let root = tempfile::tempdir().unwrap();
        let ca = Authority::new().unwrap();
        let a = ca.issue("demo.localhost", &[], false, root.path()).unwrap();
        let key = fs::read_to_string(a.key).unwrap();
        assert_ne!(key, ca.key);
        assert_ne!(fs::read_to_string(a.cert).unwrap(), ca.cert);
        let b = ca.issue("127.0.0.1", &[], false, root.path()).unwrap();
        assert_ne!(key, fs::read_to_string(b.key).unwrap());
        assert!(ca.issue("example.com", &[], false, root.path()).is_err());
        assert!(ca
            .issue(
                "demo.localhost",
                &["example.com".into()],
                false,
                root.path()
            )
            .is_err());
        assert!(ca.issue("127.0.0.1", &[], true, root.path()).is_err());
    }
}
