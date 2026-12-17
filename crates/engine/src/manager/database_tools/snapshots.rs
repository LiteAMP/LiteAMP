use super::{io_error, open_sql, Client, DatabaseSnapshot, Manager, ServiceId};
use crate::config::{private_dir, write_atomic};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufReader, Seek},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct Manifest {
    snapshot: DatabaseSnapshot,
    sha256: String,
}

fn digest(file: &mut BufReader<File>) -> Result<String, String> {
    let mut hash = Sha256::new();
    io::copy(file, &mut hash).map_err(io_error)?;
    file.rewind().map_err(io_error)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn manifest(dir: &Path, key: &str) -> Result<Manifest, String> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid snapshot identifier.".into());
    }
    let path = dir.join(format!("{key}.json"));
    let meta = path.symlink_metadata().map_err(io_error)?;
    if !meta.is_file() || meta.len() > 4096 {
        return Err("Invalid snapshot metadata.".into());
    }
    let record: Manifest = serde_json::from_slice(&fs::read(path).map_err(io_error)?)
        .map_err(|_| "Invalid snapshot metadata.")?;
    if record.snapshot.id != key {
        return Err("Mismatched snapshot identifier.".into());
    }
    Ok(record)
}

fn verified_sql(dir: &Path, key: &str) -> Result<BufReader<File>, String> {
    let record = manifest(dir, key)?;
    let mut input = open_sql(&dir.join(format!("{key}.sql")))?;
    if digest(&mut input)? != record.sha256 {
        return Err(
            "This snapshot has changed or is incomplete. The database was left untouched.".into(),
        );
    }
    Ok(input)
}

fn save(client: &Client, dir: &Path, name: &str) -> Result<String, String> {
    private_dir(dir)?;
    let id = Uuid::new_v4().simple().to_string();
    let sql = dir.join(format!("{id}.sql"));
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    client.dump(&sql)?;
    // Commit the metadata last. An interrupted dump is never listed as recoverable.
    let result = (|| {
        let mut file = open_sql(&sql)?;
        let record = Manifest {
            snapshot: DatabaseSnapshot {
                id: id.clone(),
                name: name.to_owned(),
                created,
                size: file.get_ref().metadata().map_err(io_error)?.len(),
            },
            sha256: digest(&mut file)?,
        };
        write_atomic(
            &dir.join(format!("{id}.json")),
            &serde_json::to_vec(&record).map_err(|e| e.to_string())?,
        )
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(sql);
        return Err(error);
    }
    Ok(id)
}

impl Manager {
    fn snapshot_dir(&self, id: ServiceId) -> Result<PathBuf, String> {
        if !matches!(id, ServiceId::Mysql | ServiceId::Postgresql) {
            return Err("Select a database service.".into());
        }
        let mut path = self.home.clone();
        let mut expected = path.canonicalize().map_err(io_error)?;
        for component in ["projects", &self.cfg.selected, id.folder(), "snapshots"] {
            path.push(component);
            expected.push(component);
            if path.try_exists().map_err(io_error)?
                && path.canonicalize().map_err(io_error)? != expected
            {
                return Err("Snapshot storage must belong to the selected project.".into());
            }
        }
        Ok(path)
    }

    pub fn db_snapshots(&self, id: ServiceId) -> Result<Vec<DatabaseSnapshot>, String> {
        let dir = self.snapshot_dir(id)?;
        let mut entries = Vec::new();
        if dir.try_exists().map_err(io_error)? {
            for item in fs::read_dir(&dir).map_err(io_error)? {
                let path = item.map_err(io_error)?.path();
                if let Some(key) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".json"))
                {
                    if let Ok(record) = manifest(&dir, key) {
                        entries.push(record.snapshot);
                    }
                }
            }
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.created));
        Ok(entries)
    }

    pub fn db_snapshot(&mut self, id: ServiceId, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err("Enter a snapshot name of 1 to 80 characters on a single line.".into());
        }
        save(&self.database_client(id)?, &self.snapshot_dir(id)?, name)?;
        Ok(())
    }

    pub fn db_delete_snapshot(&mut self, id: ServiceId, key: &str) -> Result<(), String> {
        let dir = self.snapshot_dir(id)?;
        manifest(&dir, key)?;
        let sql = dir.join(format!("{key}.sql"));
        if sql.try_exists().map_err(io_error)? {
            fs::remove_file(sql).map_err(io_error)?;
        }
        fs::remove_file(dir.join(format!("{key}.json"))).map_err(io_error)
    }

    pub fn db_restore(&mut self, id: ServiceId, key: &str) -> Result<(), String> {
        let dir = self.snapshot_dir(id)?;
        self.replace_with_backup(
            id,
            &dir,
            verified_sql(&dir, key)?,
            "Before snapshot restore",
        )
    }

    pub fn db_import(&mut self, id: ServiceId, path: &Path) -> Result<(), String> {
        self.replace_with_backup(
            id,
            &self.snapshot_dir(id)?,
            open_sql(path)?,
            "Before SQL import",
        )
    }

    fn replace_with_backup(
        &mut self,
        id: ServiceId,
        dir: &Path,
        input: BufReader<File>,
        name: &str,
    ) -> Result<(), String> {
        let client = self.database_client(id)?;
        // Keep PHP requests out while the selected database is incomplete.
        self.paused(&[], |_| {
            let key = save(&client, dir, name)?;
            // MySQL DDL commits implicitly. Always have a checked local copy open
            // and ready for recovery before issuing the first destructive command.
            let backup = verified_sql(dir, &key)?;
            if let Err(reason) = client.replace(input) {
                return match client.replace(backup) {
                    Ok(()) => Err(format!("{reason} Recovered the previous database from the safety snapshot.")),
                    Err(error) => Err(format!("{reason} Recovery also failed. {error} Keep the “{name}” snapshot ({key}) for manual recovery.")),
                };
            }
            Ok(())
        })
    }
}
