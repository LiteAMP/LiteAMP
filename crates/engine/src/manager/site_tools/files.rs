use super::{err, Report, SiteProgress};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(300);

#[derive(Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Fingerprint {
    pub size: u64,
    pub files: u64,
    digest: String,
}

// Never dereference a link (including Windows directory junctions) or
// accidentally read a pipe, socket or device as part of a website.
pub(super) fn plain(path: &Path) -> Result<fs::Metadata, String> {
    let meta = path
        .symlink_metadata()
        .map_err(|e| format!("Cannot read {}. {e}", path.display()))?;
    validate(path, meta)
}

fn validate(path: &Path, meta: fs::Metadata) -> Result<fs::Metadata, String> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(format!(
                "Remove the link or junction at {} before continuing.",
                path.display()
            ));
        }
    }
    if !meta.is_dir() && !meta.is_file() {
        return Err(format!(
            "Cannot include a link or special file at {}.",
            path.display()
        ));
    }
    Ok(meta)
}

pub(super) fn checked_sql(path: &Path, notify: &dyn Fn(u64, u64)) -> Result<Fingerprint, String> {
    let meta = plain(path)?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("Missing or empty database backup.".into());
    }
    let mut hash = Sha256::new();
    let mut source = fs::File::open(path).map_err(err)?;
    let mut buffer = vec![0; 128 * 1024];
    let mut last = Instant::now();
    let mut size = 0;
    notify(0, meta.len());
    loop {
        let n = source.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        size += n as u64;
        if last.elapsed() >= INTERVAL && size < meta.len() {
            notify(size, meta.len());
            last = Instant::now();
        }
    }
    if size != meta.len() {
        return Err("The database dump changed during verification.".into());
    }
    notify(size, meta.len());
    Ok(Fingerprint {
        size,
        files: 1,
        digest: format!("{:x}", hash.finalize()),
    })
}

// Inventory uses directory-entry metadata and holds no list of all files.
// The actual copy independently validates each path before opening it.
fn scan(
    root: &Path,
    depth: usize,
    stats: &mut SiteProgress,
    last: &mut Instant,
    notify: Report<'_>,
) -> Result<(), String> {
    if depth > 128 {
        return Err("The project has more than 128 nested folders.".into());
    }
    for item in fs::read_dir(root).map_err(err)? {
        let entry = item.map_err(err)?;
        let path = entry.path();
        let meta = validate(&path, entry.metadata().map_err(err)?)?;
        if meta.is_dir() {
            scan(&path, depth + 1, stats, last, notify)?;
        } else {
            stats.files += 1;
            stats.bytes += meta.len();
            if last.elapsed() >= INTERVAL {
                (notify.0)(stats.clone());
                *last = Instant::now();
            }
        }
    }
    Ok(())
}

struct CopyTree<'a> {
    root: &'a Path,
    notify: Report<'a>,
    activity: SiteProgress,
    last: Instant,
    hash: Sha256,
    report: Fingerprint,
    buffer: Vec<u8>,
}

impl CopyTree<'_> {
    fn publish(&mut self, partial: u64, folder: Option<&Path>) {
        self.activity.files = self.report.files;
        self.activity.bytes = self.report.size + partial;
        // Derive a relative directory label only when reporting progress.
        self.activity.folder = folder
            .and_then(|path| path.strip_prefix(self.root).ok())
            .unwrap_or_else(|| Path::new(""))
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
        (self.notify.0)(self.activity.clone());
        self.last = Instant::now();
    }
    fn copy(&mut self, from: &Path, to: &Path, depth: usize) -> Result<(), String> {
        if depth > 128 {
            return Err("The project has more than 128 nested folders.".into());
        }
        let meta = plain(from)?;
        if meta.is_dir() {
            self.hash.update(b"D");
            if depth != 0 {
                fs::create_dir(to).map_err(err)?;
            }
            let mut entries = fs::read_dir(from)
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?;
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let name = entry.file_name();
                let bytes = name.as_encoded_bytes();
                self.hash.update((bytes.len() as u64).to_le_bytes());
                self.hash.update(bytes);
                self.copy(&entry.path(), &to.join(name), depth + 1)?;
            }
            self.hash.update(b"E");
        } else {
            self.hash.update(b"F");
            self.hash.update(meta.len().to_le_bytes());
            let mut source = fs::File::open(from).map_err(err)?;
            let mut output = fs::File::create_new(to).map_err(err)?;
            let mut written = 0;
            loop {
                let count = source.read(&mut self.buffer).map_err(err)?;
                if count == 0 {
                    break;
                }
                let part = &self.buffer[..count];
                output.write_all(part).map_err(err)?;
                self.hash.update(part);
                written += count as u64;
                if written < meta.len() && self.last.elapsed() >= INTERVAL {
                    self.publish(written, from.parent());
                }
            }
            if written != meta.len()
                || meta.modified().ok() != source.metadata().map_err(err)?.modified().ok()
            {
                return Err(format!(
                    "{} changed during the copy. Pause external writes and try again.",
                    from.display()
                ));
            }
            self.report.size += written;
            self.report.files += 1;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // Preserve executable bits without copying setuid/setgid.
                output
                    .set_permissions(fs::Permissions::from_mode(
                        meta.permissions().mode() & 0o777,
                    ))
                    .map_err(err)?;
            }
            #[cfg(windows)]
            if meta.permissions().readonly() {
                output.set_permissions(meta.permissions()).map_err(err)?;
            }
            drop(output);
            if self.last.elapsed() >= INTERVAL {
                self.publish(0, from.parent());
            }
        }
        Ok(())
    }
}

// Both endpoints are directories. The destination was reserved exclusively
// for this operation. Empty directories and hidden files count in the hash.
pub(super) fn tree(
    from: &Path,
    to: &Path,
    phase: &'static str,
    notify: Report<'_>,
    known: Option<&Fingerprint>,
) -> Result<Fingerprint, String> {
    if !plain(from)?.is_dir() || !plain(to)?.is_dir() {
        return Err("The website folder is missing.".into());
    }
    let from = from.canonicalize().map_err(err)?;
    let to = to.canonicalize().map_err(err)?;
    if to.starts_with(&from) || from.starts_with(&to) {
        return Err("Choose a separate destination outside the site.".into());
    }
    let (total_files, total_bytes) = if let Some(fingerprint) = known {
        (fingerprint.files, fingerprint.size)
    } else {
        let mut stats = SiteProgress {
            phase: "scan",
            ..Default::default()
        };
        (notify.0)(stats.clone());
        scan(&from, 0, &mut stats, &mut Instant::now(), notify)?;
        (notify.0)(stats.clone());
        (stats.files, stats.bytes)
    };
    let mut copy = CopyTree {
        root: &from,
        notify,
        activity: SiteProgress {
            phase,
            total_files,
            total_bytes,
            ..Default::default()
        },
        last: Instant::now(),
        hash: Sha256::new(),
        report: Fingerprint::default(),
        buffer: vec![0; 128 * 1024],
    };
    copy.publish(0, None);
    copy.copy(&from, &to, 0)?;
    if (copy.report.files, copy.report.size) != (total_files, total_bytes) {
        return Err(
            "File counts or sizes changed during the copy. Check the source and try again.".into(),
        );
    }
    copy.publish(0, None);
    copy.report.digest = format!("{:x}", copy.hash.finalize());
    Ok(copy.report)
}
