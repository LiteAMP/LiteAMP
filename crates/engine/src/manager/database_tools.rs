//! Database tools use only the selected project's restricted account and the
//! client utilities shipped with its running server. No extra daemon is needed.
use super::{Credentials, Manager, ServiceId};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

mod native;
mod results;
mod snapshots;
#[cfg(test)]
mod tests;

#[derive(Debug, Serialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub truncated: bool,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DatabaseSnapshot {
    pub id: String,
    pub name: String,
    pub created: u64,
    pub size: u64,
}

struct Client {
    db: Credentials,
    work: PathBuf,
    binary: PathBuf,
    postgres: bool,
    maria: bool,
}

const PAGE: usize = 100;

fn io_error(e: io::Error) -> String {
    e.to_string()
}

// Check the opened file before dropping any objects. Keep the same handle
// through validation, backup and restore.
fn open_sql(path: &Path) -> Result<BufReader<File>, String> {
    if !path.is_absolute() || !path.symlink_metadata().map_err(io_error)?.is_file() {
        return Err("Choose a regular SQL file.".into());
    }
    let mut input = BufReader::new(File::open(path).map_err(io_error)?);
    let bytes = input.fill_buf().map_err(io_error)?;
    let header = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if header.iter().all(u8::is_ascii_whitespace)
        || header.contains(&0)
        || header.starts_with(b"PGDMP")
        || header.starts_with(b"PK\x03\x04")
        || header.starts_with(b"\x1f\x8b")
    {
        return Err("Choose a non-empty, uncompressed SQL text dump.".into());
    }
    Ok(input)
}

impl Manager {
    fn database_client(&mut self, id: ServiceId) -> Result<Client, String> {
        self.reconcile();
        let db = self.credentials(id)?;
        let project = self.cfg.current();
        let settings = project.settings(&self.cfg.settings);
        Ok(Client {
            db,
            work: self.work().join(id.folder()),
            binary: id.path(&settings).into(),
            postgres: id == ServiceId::Postgresql,
            maria: id == ServiceId::Mysql && project.mariadb,
        })
    }

    pub fn db_tables(&mut self, id: ServiceId) -> Result<Vec<String>, String> {
        Ok(self
            .database_client(id)?
            .tables()?
            .into_iter()
            .map(|(name, _)| name)
            .collect())
    }

    pub fn db_preview(
        &mut self,
        id: ServiceId,
        table: &str,
        offset: u32,
    ) -> Result<QueryResult, String> {
        let client = self.database_client(id)?;
        // Resolve against the inventory. Do not splice a renderer-supplied
        // identifier into SQL, even for tables with punctuation in their names.
        let qualified = client
            .tables()?
            .into_iter()
            .find(|(name, _)| name == table)
            .ok_or("The table no longer exists. Refresh the table list.")?
            .1;
        let mut preview = client.query(
            &format!(
                "SELECT * FROM {qualified} LIMIT {} OFFSET {offset};",
                PAGE + 1
            ),
            PAGE,
        )?;
        // mysql --xml only emits column labels when a row exists.
        if !client.postgres && preview.columns.is_empty() {
            let fields = client.query(&format!("SHOW COLUMNS FROM {qualified};"), 4096)?;
            preview.columns = fields
                .rows
                .into_iter()
                .filter_map(|row| row.into_iter().next().flatten())
                .collect();
        }
        Ok(preview)
    }

    pub fn db_query(&mut self, id: ServiceId, sql: &str) -> Result<QueryResult, String> {
        if sql.trim().is_empty() || sql.len() > 65536 || sql.contains('\0') {
            return Err("Enter SQL text up to 64 KiB. Use Import for a larger dump.".into());
        }
        self.database_client(id)?.query(sql, PAGE)
    }

    pub fn db_export(&mut self, id: ServiceId, path: &Path) -> Result<(), String> {
        self.database_client(id)?.dump(path)
    }

    pub(super) fn dump_site_db_progress(
        &mut self,
        id: ServiceId,
        path: &Path,
        progress: &(dyn Fn(u64, u64) + Sync),
    ) -> Result<(), String> {
        self.database_client(id)?
            .dump_progress(path, Some(progress))
    }

    // The full-site caller takes a separate safety snapshot of both files and data.
    pub(super) fn load_site_db_progress(
        &mut self,
        id: ServiceId,
        path: &Path,
        progress: &(dyn Fn(u64, u64) + Sync),
    ) -> Result<(), String> {
        self.database_client(id)?
            .replace_progress(open_sql(path)?, Some(progress))
    }
}

impl Client {
    fn tables(&self) -> Result<Vec<(String, String)>, String> {
        let sql = if self.postgres {
            "SELECT table_schema, table_name FROM information_schema.tables
             WHERE table_schema <> 'information_schema' AND left(table_schema, 3) <> 'pg_'
             ORDER BY table_schema, table_name;"
        } else {
            "SELECT table_schema, table_name FROM information_schema.tables
             WHERE table_schema = database() ORDER BY table_name;"
        };
        let result = self.query(sql, 10_000)?;
        if result.truncated {
            return Err("The project has too many tables to browse. Use the SQL console.".into());
        }
        let mut tables = Vec::new();
        for row in result.rows {
            let [Some(schema), Some(name)] = row.as_slice() else {
                return Err("Could not read the database's table list.".into());
            };
            let entry = if self.postgres {
                let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
                let label = if schema == "public" && !name.contains('.') {
                    name.clone()
                } else if schema.contains('.') || name.contains('.') {
                    format!("{}.{}", quote(schema), quote(name))
                } else {
                    format!("{schema}.{name}")
                };
                (label, format!("{}.{}", quote(schema), quote(name)))
            } else {
                (name.clone(), format!("`{}`", name.replace('`', "``")))
            };
            tables.push(entry);
        }
        Ok(tables)
    }
}
