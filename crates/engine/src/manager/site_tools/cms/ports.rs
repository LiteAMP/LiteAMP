use super::{connection, err, files, fs, Credentials, Path, PathBuf, PortChange};
use std::io::Write;

#[cfg(test)]
mod tests;

// Only accept the literal declarations emitted by the templates. In particular
// never evaluate PHP, replace a connection variable, or edit a remote host.
fn literal<'a>(text: &'a str, key: &str) -> Option<(usize, &'a str)> {
    let (prefix, suffix) = if key.starts_with('$') {
        (format!("public {key} = "), ";")
    } else {
        (format!("define('{key}', "), ");")
    };
    let mut fields = text.lines().enumerate().filter(|(_, line)| {
        // Reject duplicate declarations, including a second non-literal one.
        let line = line.trim_start();
        !line.starts_with("//")
            && !line.starts_with('#')
            && line.match_indices(key).any(|(i, _)| {
                !line[i + key.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            })
    });
    let (index, line) = fields.next()?;
    // The generated declarations precede the runtime logic. If determining
    // whether this line is executable would require PHP parsing, leave it alone.
    if fields.next().is_some()
        || text
            .lines()
            .take(index)
            .any(|line| line.contains("/*") || line.contains("<<<") || line.contains("?>"))
    {
        return None;
    }
    let value = line.trim().strip_prefix(&prefix)?.strip_suffix(suffix)?;
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    Some((index, value.strip_prefix(quote)?.strip_suffix(quote)?))
}

fn retarget(text: &str, wp: bool, db: &Credentials) -> Option<String> {
    if text.lines().next()?.trim() != "<?php" || (!wp && literal(text, "$dbtype")?.1 != "mysqli") {
        return None;
    }
    for ((constant, value), property) in
        connection(db)
            .into_iter()
            .zip(["$db", "$user", "$password"])
    {
        if literal(text, if wp { constant } else { property })?.1 != value {
            return None;
        }
    }
    let (index, host) = literal(text, if wp { "DB_HOST" } else { "$host" })?;
    // The saved port may already differ from LiteAMP's last known port.
    let digits = host.strip_prefix("127.0.0.1:")?;
    if !digits.bytes().all(|c| c.is_ascii_digit()) || digits.parse::<u16>().ok()? == 0 {
        return None;
    }
    let mut updated = String::with_capacity(text.len());
    for (number, line) in text.split_inclusive('\n').enumerate() {
        if number == index {
            let target = format!("127.0.0.1:{}", db.port);
            updated.push_str(&line.replacen(host, &target, 1));
        } else {
            updated.push_str(line);
        }
    }
    Some(updated)
}

fn read_config(path: &Path) -> Result<(String, fs::Permissions), String> {
    let parent = path.parent().ok_or("Missing site folder.")?;
    if !path.is_absolute() || !files::plain(parent)?.is_dir() {
        return Err("Choose an existing site folder.".into());
    }
    let meta = files::plain(path)?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err("Expected a regular CMS configuration file of at most 1 MiB.".into());
    }
    Ok((fs::read_to_string(path).map_err(err)?, meta.permissions()))
}

impl PortChange {
    pub(super) fn prepare(
        path: PathBuf,
        wp: bool,
        db: &Credentials,
    ) -> Result<Option<Self>, String> {
        let (original, _) = read_config(&path)?;
        let updated = retarget(&original, wp, db).ok_or_else(|| {
            let file = if wp { "wp-config.php" } else { "configuration.php" };
            format!("Cannot verify the local database connection in {file}. Check the database name, user, password and 127.0.0.1 port against this project's connection details.")
        })?;
        Ok((original != updated).then_some(Self {
            path,
            original,
            updated,
        }))
    }

    pub(crate) fn apply(&self) -> Result<(), String> {
        self.replace(&self.original, &self.updated)
    }

    pub(crate) fn rollback(&self) -> Result<(), String> {
        self.replace(&self.updated, &self.original)
    }

    fn replace(&self, expected: &str, replacement: &str) -> Result<(), String> {
        let path = &self.path;
        let (current, permissions) = read_config(path)?;
        if current != expected {
            return Err(
                "The CMS configuration changed during the update. Check the file and retry.".into(),
            );
        }
        let mut temp = tempfile::Builder::new()
            .suffix(".php")
            .tempfile_in(path.parent().ok_or("Missing site folder.")?)
            .map_err(err)?;
        temp.write_all(replacement.as_bytes()).map_err(err)?;
        temp.as_file().sync_all().map_err(err)?;
        #[cfg(unix)]
        temp.as_file().set_permissions(permissions).map_err(err)?;
        // Joomla can make configuration.php read-only. Windows requires us to
        // clear that bit on the original before replacement. persist() clears
        // it on the replacement too, so stage the final attributes first.
        #[cfg(windows)]
        if permissions.readonly() {
            let staged = temp.into_temp_path().keep().map_err(err)?;
            let mut writable = permissions.clone();
            #[allow(clippy::permissions_set_readonly_false)]
            writable.set_readonly(false);
            let result = fs::set_permissions(&staged, permissions.clone())
                .and_then(|()| fs::set_permissions(path, writable.clone()))
                .and_then(|()| fs::rename(&staged, path));
            if let Err(e) = result {
                let _ = fs::set_permissions(&staged, writable);
                let _ = fs::remove_file(staged);
                fs::set_permissions(path, permissions).map_err(err)?;
                return Err(err(e));
            }
            return Ok(());
        }
        temp.persist(path).map(|_| ()).map_err(err)
    }
}
