use super::{err, Report, SiteProgress};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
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

// This quick inventory is only an estimate for progress. Directory entries can
// be stale and editors may save files before we reach them during a long copy.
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
        let meta = match entry.metadata() {
            Ok(meta) => validate(&path, meta)?,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(err(e)),
        };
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

// Keep only metadata and a content hash for each staged file. Unchanged files
// need no further reads or writes during the final consistency check.
#[derive(PartialEq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
}

impl Stamp {
    fn read(meta: &fs::Metadata) -> Result<Self, String> {
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().map_err(err)?,
        })
    }
}

enum Staged {
    Directory,
    File(Option<Stamp>, [u8; 32]),
}

struct CopyTree<'a> {
    root: &'a Path,
    notify: Report<'a>,
    activity: SiteProgress,
    last: Instant,
    hash: Sha256,
    report: Fingerprint,
    buffer: Vec<u8>,
    live: bool,
    legacy: bool,
    staged: BTreeMap<PathBuf, Staged>,
    previous: BTreeMap<PathBuf, Staged>,
    changed: Option<PathBuf>,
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
        let relative = from.strip_prefix(self.root).map_err(err)?;
        let meta = match from.symlink_metadata() {
            Ok(meta) => validate(from, meta)?,
            Err(e) if self.live && depth > 0 && e.kind() == ErrorKind::NotFound => {
                self.changed.get_or_insert_with(|| relative.to_owned());
                return Ok(());
            }
            Err(e) => return Err(format!("Cannot read {}. {e}", from.display())),
        };
        let prior = self.previous.remove(relative);
        if depth == 0 && (!meta.is_dir() || !plain(to)?.is_dir()) {
            return Err("The website folder changed during the copy.".into());
        }
        if meta.is_dir() {
            self.hash.update(b"D");
            if depth != 0 {
                match prior {
                    None => {
                        fs::create_dir(to).map_err(err)?;
                        self.changed.get_or_insert_with(|| relative.to_owned());
                    }
                    Some(Staged::Directory) if plain(to)?.is_dir() => {}
                    _ => return Err(changing(relative)),
                }
                if self.live {
                    self.staged.insert(relative.to_owned(), Staged::Directory);
                }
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
            let stamp = Stamp::read(&meta)?;
            let cached = match prior {
                Some(Staged::File(Some(old), digest)) if old == stamp => Some(digest),
                Some(Staged::File(..)) => {
                    // Replace only a file we created in this private staging tree.
                    remove_staged(to, false)?;
                    None
                }
                Some(Staged::Directory) => return Err(changing(relative)),
                None => None,
            };
            let (stable, digest) = if let Some(digest) = cached {
                (true, digest)
            } else {
                self.changed.get_or_insert_with(|| relative.to_owned());
                self.write_file(from, to, &meta, &stamp)?
            };
            if !self.legacy {
                self.hash.update(digest);
            }
            if self.live {
                self.staged.insert(
                    relative.to_owned(),
                    Staged::File(stable.then_some(stamp), digest),
                );
            }
            self.report.size += meta.len();
            self.report.files += 1;
            if self.last.elapsed() >= INTERVAL {
                self.publish(0, from.parent());
            }
        }
        Ok(())
    }

    fn write_file(
        &mut self,
        from: &Path,
        to: &Path,
        meta: &fs::Metadata,
        stamp: &Stamp,
    ) -> Result<(bool, [u8; 32]), String> {
        let mut source = fs::File::open(from).map_err(err)?;
        let mut output = fs::File::create_new(to).map_err(err)?;
        let mut content = Sha256::new();
        let mut written = 0;
        // A continuously growing log must not keep the operation open forever.
        while written < stamp.len {
            let limit = (stamp.len - written).min(self.buffer.len() as u64) as usize;
            let count = source.read(&mut self.buffer[..limit]).map_err(err)?;
            if count == 0 {
                break;
            }
            let part = &self.buffer[..count];
            output.write_all(part).map_err(err)?;
            if self.legacy {
                // Version 1 hashed raw contents inline, before incremental copies.
                self.hash.update(part);
            } else {
                content.update(part);
            }
            written += count as u64;
            if written < stamp.len && self.last.elapsed() >= INTERVAL {
                self.publish(written, from.parent());
            }
        }
        let stable =
            written == stamp.len && Stamp::read(&source.metadata().map_err(err)?)? == *stamp;
        if !stable && !self.live {
            return Err(super::MISMATCH.into());
        }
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
        Ok((stable, content.finalize().into()))
    }

    fn recheck(&mut self, to: &Path) -> Result<(), String> {
        // Limit retries when a build, editor or log writer never settles.
        for _ in 0..3 {
            self.activity.phase = "recheck";
            self.activity.total_files = self.report.files;
            self.activity.total_bytes = self.report.size;
            self.previous = std::mem::take(&mut self.staged);
            self.changed = None;
            self.report = Fingerprint::default();
            self.hash = Sha256::new();
            self.publish(0, None);
            self.copy(self.root, to, 0)?;
            // Validate missing subtrees from the top down before removing
            // their staged contents. The normal walk did not visit them.
            for (relative, entry) in &self.previous {
                if matches!(entry, Staged::Directory) && !plain(&to.join(relative))?.is_dir() {
                    return Err(changing(relative));
                }
            }
            // Children sort after parents. Only remove entries we staged.
            for (relative, entry) in self.previous.iter().rev() {
                remove_staged(&to.join(relative), matches!(entry, Staged::Directory))?;
                self.changed.get_or_insert_with(|| relative.clone());
            }
            if self.changed.is_none() {
                return Ok(());
            }
        }
        Err(changing(self.changed.as_deref().unwrap_or(self.root)))
    }
}

fn changing(path: &Path) -> String {
    format!(
        "The site keeps changing near {}. Pause editors, builds or other writes and try again.",
        path.display()
    )
}

fn remove_staged(path: &Path, directory: bool) -> Result<(), String> {
    let meta = plain(path)?;
    if directory != meta.is_dir() {
        return Err("A staged file was replaced during the copy.".into());
    }
    if directory {
        return fs::remove_dir(path).map_err(err);
    }
    #[cfg(windows)]
    if meta.permissions().readonly() {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)] // Windows-only staging file.
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).map_err(err)?;
    }
    fs::remove_file(path).map_err(err)
}

// Both endpoints are directories. The destination was reserved exclusively
// for this operation. Empty directories and hidden files count in the hash.
pub(super) fn tree(
    from: &Path,
    to: &Path,
    phase: &'static str,
    notify: Report<'_>,
    known: Option<(&Fingerprint, u8)>,
) -> Result<Fingerprint, String> {
    if !plain(from)?.is_dir() || !plain(to)?.is_dir() {
        return Err("The website folder is missing.".into());
    }
    let from = from.canonicalize().map_err(err)?;
    let to = to.canonicalize().map_err(err)?;
    if to.starts_with(&from) || from.starts_with(&to) {
        return Err("Choose a separate destination outside the site.".into());
    }
    let (total_files, total_bytes) = if let Some((fingerprint, _)) = known {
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
        live: known.is_none(),
        legacy: matches!(known, Some((_, 1))),
        staged: BTreeMap::new(),
        previous: BTreeMap::new(),
        changed: None,
    };
    copy.publish(0, None);
    copy.copy(&from, &to, 0)?;
    if copy.live {
        copy.activity.total_files = copy.report.files;
        copy.activity.total_bytes = copy.report.size;
        copy.publish(0, None);
        copy.recheck(&to)?;
    } else if (copy.report.files, copy.report.size) != (total_files, total_bytes) {
        return Err(super::MISMATCH.into());
    }
    copy.activity.total_files = copy.report.files;
    copy.activity.total_bytes = copy.report.size;
    copy.publish(0, None);
    copy.report.digest = format!("{:x}", copy.hash.finalize());
    Ok(copy.report)
}
