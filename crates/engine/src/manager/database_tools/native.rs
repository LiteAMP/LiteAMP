use super::{io_error, results, Client, QueryResult};
use crate::db::{command, private_file, sibling};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const OUTPUT_LIMIT: u64 = 8 * 1024 * 1024;
const PG_GUARD: &str = "Use a current PostgreSQL client with restricted mode support.";
const REPORT_INTERVAL: Duration = Duration::from_millis(350);
type Progress<'a> = &'a (dyn Fn(u64, u64) + Sync);

enum Job<'a> {
    Dump(&'a File),
    Load(BufReader<File>),
    Query { sql: &'a str, null: &'a str },
}

impl Client {
    pub(super) fn dump(&self, path: &Path) -> Result<(), String> {
        self.dump_progress(path, None)
    }

    pub(super) fn dump_progress(
        &self,
        path: &Path,
        progress: Option<Progress<'_>>,
    ) -> Result<(), String> {
        if !path.is_absolute() || path.try_exists().map_err(io_error)? {
            return Err("Choose a new file for the database export.".into());
        }
        let file = NamedTempFile::new_in(path.parent().ok_or("Choose a destination folder.")?)
            .map_err(io_error)?;
        self.run(Job::Dump(file.as_file()), progress)?;
        file.as_file().sync_all().map_err(io_error)?;
        let size = file.as_file().metadata().map_err(io_error)?.len();
        if size == 0 {
            return Err("The database client produced an empty dump.".into());
        }
        file.persist_noclobber(path)
            .map_err(|e| format!("Could not save the SQL dump. {e}"))?;
        if let Some(report) = progress {
            report(size, 0);
        }
        Ok(())
    }

    pub(super) fn replace(&self, input: BufReader<File>) -> Result<(), String> {
        self.replace_progress(input, None)
    }

    pub(super) fn replace_progress(
        &self,
        input: BufReader<File>,
        progress: Option<Progress<'_>>,
    ) -> Result<(), String> {
        self.run(Job::Load(input), progress)?;
        Ok(())
    }

    pub(super) fn query(&self, sql: &str, limit: usize) -> Result<QueryResult, String> {
        let null = Uuid::new_v4().simple().to_string();
        let output = self.run(Job::Query { sql, null: &null }, None)?;
        if output.len() as u64 > OUTPUT_LIMIT {
            return Err("Query output exceeds 8 MiB. Select fewer columns or add a LIMIT.".into());
        }
        results::parse(&output, self.postgres, limit, &null)
    }

    fn command(&self, job: &Job<'_>) -> Result<(Command, NamedTempFile), String> {
        let dump = matches!(job, Job::Dump(_));
        let db = &self.db;
        // Validate again at the options-file boundary. Passwords are generated
        // hex strings and never passed in argv, SQL or environment variables.
        if db.password.is_empty() || !db.password.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err("Invalid generated database password.".into());
        }
        if self.postgres {
            let secret = private_file(
                &self.work,
                &format!(
                    "127.0.0.1:{}:{}:{}:{}\n",
                    db.port, db.database, db.user, db.password
                ),
            )?;
            let exe = sibling(&self.binary, if dump { "pg_dump" } else { "psql" })?;
            let mut cmd = command(&exe, &self.work);
            cmd.env("PGPASSFILE", secret.path())
                .env("PGCONNECT_TIMEOUT", "5")
                .env("PGCLIENTENCODING", "UTF8")
                .args([
                    "-h",
                    "127.0.0.1",
                    "-p",
                    &db.port.to_string(),
                    "-U",
                    &db.user,
                    "-w",
                ]);
            if dump {
                cmd.args([
                    "--no-owner",
                    "--no-acl",
                    "--no-tablespaces",
                    "--no-publications",
                    "--no-subscriptions",
                ]);
            } else {
                cmd.args([
                    "-X",
                    "-q",
                    "--csv",
                    "-v",
                    "ON_ERROR_STOP=1",
                    "-v",
                    "VERBOSITY=sqlstate",
                ]);
                if let Job::Query { null, .. } = job {
                    // psql's default CSV format emits empty text and NULL identically.
                    cmd.arg("-P").arg(format!("null={null}"));
                }
            }
            cmd.arg(&db.database);
            return Ok((cmd, secret));
        }
        let tool = if dump { "mysqldump" } else { "mysql" };
        let exe = if self.maria {
            sibling(&self.binary, if dump { "mariadb-dump" } else { "mariadb" })
                .or_else(|_| sibling(&self.binary, tool))?
        } else {
            sibling(&self.binary, tool)?
        };
        let secret = private_file(&self.work, &format!("[client]\npassword={}\n", db.password))?;
        let mut cmd = command(&exe, &self.work);
        cmd.arg(format!("--defaults-file={}", secret.path().display()))
            .env("MYSQL_TEST_LOGIN_FILE", self.work.join(".no-login-file"))
            .arg(format!("--user={}", db.user))
            .arg(format!("--port={}", db.port))
            .args([
                "--host=127.0.0.1",
                "--protocol=TCP",
                "--default-character-set=utf8mb4",
            ]);
        if dump {
            cmd.args([
                "--single-transaction",
                "--quick",
                "--no-tablespaces",
                "--hex-blob",
                "--routines",
                "--events",
                "--triggers",
                "--skip-lock-tables",
            ]);
            if !self.maria {
                cmd.args(["--set-gtid-purged=OFF", "--column-statistics=0"]);
            }
        } else {
            // In noninteractive binary mode, the mysql and mariadb clients
            // disable shell, source and other local commands. No local infile.
            cmd.args([
                "--batch",
                "--binary-mode",
                "--local-infile=0",
                "--connect-timeout=5",
                "--quick",
                "--xml",
                "--binary-as-hex",
            ]);
        }
        if !matches!(job, Job::Load(_)) {
            cmd.arg(&db.database);
        }
        Ok((cmd, secret))
    }

    fn send_input(
        &self,
        mut stdin: impl Write,
        job: &mut Job<'_>,
        progress: Option<Progress<'_>>,
        total: u64,
    ) -> io::Result<u64> {
        if self.postgres {
            // An older psql fails closed here (ON_ERROR_STOP), before
            // any project data is changed or untrusted SQL is read.
            writeln!(stdin, "\\restrict {}", Uuid::new_v4().simple())?;
        }
        match job {
            Job::Query { sql, .. } => {
                writeln!(stdin, "{sql}")?;
                Ok(0)
            }
            Job::Load(input) => {
                if self.postgres {
                    // The project owns its objects but cannot recreate the database.
                    // pg_dump assumes the initial public schema still exists.
                    writeln!(
                        stdin,
                        "DROP OWNED BY CURRENT_USER;\nCREATE SCHEMA IF NOT EXISTS public;"
                    )?;
                } else {
                    let db = &self.db.database;
                    writeln!(stdin, "DROP DATABASE IF EXISTS `{db}`;\nCREATE DATABASE `{db}` CHARACTER SET utf8mb4;\nUSE `{db}`;")?;
                }
                stream_sql(input, &mut stdin, self.postgres, progress, total)
            }
            Job::Dump(_) => unreachable!(),
        }
    }

    fn run(&self, mut job: Job<'_>, progress: Option<Progress<'_>>) -> Result<Vec<u8>, String> {
        let (mut cmd, _secret) = self.command(&job)?;
        let query = matches!(job, Job::Query { .. });
        let total = match (&job, progress) {
            (Job::Load(input), Some(_)) => input.get_ref().metadata().map_err(io_error)?.len(),
            _ => 0,
        };
        let dump = if let Job::Dump(file) = job {
            cmd.stdout(file.try_clone().map_err(io_error)?);
            Some(file)
        } else {
            cmd.stdin(Stdio::piped());
            if query {
                cmd.stdout(Stdio::piped());
            }
            None
        };
        if let Some(report) = progress {
            report(0, total);
        }
        let mut child = cmd.stderr(Stdio::piped()).spawn().map_err(io_error)?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take().unwrap();
        // Drain both pipes concurrently, also on failed SQL and oversized
        // results. Large dumps stream directly to or from disk.
        thread::scope(|scope| {
            let writer = scope.spawn(move || match stdin {
                Some(stdin) => self.send_input(stdin, &mut job, progress, total),
                None => Ok(0),
            });
            let errors = scope.spawn(move || bounded(stderr, 4096));
            let output = scope.spawn(move || stdout.map(|s| bounded(s, OUTPUT_LIMIT)).transpose());
            let start = Instant::now();
            let mut last_report = start;
            let mut exported = 0;
            let timeout = Duration::from_secs(if query { 30 } else { 1800 });
            let status = loop {
                if let Some(status) = child.try_wait().map_err(io_error)? {
                    break status;
                }
                // Keep the native dump process writing directly to disk. The
                // logical SQL size is unknown until it finishes.
                if let (Some(file), Some(report)) = (dump, progress) {
                    if last_report.elapsed() >= REPORT_INTERVAL {
                        if let Ok(meta) = file.metadata() {
                            // Polling alone must never reset the UI's inactivity timer.
                            if meta.len() > exported {
                                exported = meta.len();
                                report(exported, 0);
                            }
                        }
                        last_report = Instant::now();
                    }
                }
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "The database operation timed out. Check for locks or reduce its size."
                            .into(),
                    );
                }
                thread::sleep(Duration::from_millis(20));
            };
            let errors = errors
                .join()
                .map_err(|_| "Could not read database diagnostics.")?
                .map_err(io_error)?;
            if !status.success() {
                return Err(diagnostic(&errors, dump.is_some(), self.postgres));
            }
            let streamed = writer
                .join()
                .map_err(|_| "Could not send SQL.")?
                .map_err(io_error)?;
            // Reaching EOF alone does not mean that the database accepted
            // the last statement. Publish the final count only after success.
            if let (None, Some(report)) = (dump, progress) {
                report(streamed, total);
            }
            Ok(output
                .join()
                .map_err(|_| "Could not read database results.")?
                .map_err(io_error)?
                .unwrap_or_default())
        })
    }
}

fn bounded(mut source: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    source.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
    io::copy(&mut source, &mut io::sink())?;
    Ok(bytes)
}

// Count source bytes after successful writes, including consumed format
// markers but excluding LiteAMP's own database reset and guard statements.
pub(super) fn stream_sql(
    mut source: impl BufRead,
    dest: &mut impl Write,
    postgres: bool,
    progress: Option<Progress<'_>>,
    total: u64,
) -> io::Result<u64> {
    let mut bytes = 0;
    if source.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
        source.consume(3);
        bytes += 3;
    }
    if !postgres && progress.is_none() {
        return Ok(bytes + io::copy(&mut source, dest)?);
    }
    let mut line = Vec::new();
    let mut beginning = true;
    let mut last_report = Instant::now();
    loop {
        if postgres {
            // pg_dump may already have a restrict/unrestrict pair. Never
            // accept a key from the file as the client's actual guard.
            line.clear();
            if source.by_ref().take(8192).read_until(b'\n', &mut line)? == 0 {
                break;
            }
            let marker = beginning
                && (line.starts_with(b"\\restrict ") || line.starts_with(b"\\unrestrict "));
            if !marker {
                dest.write_all(&line)?;
            }
            beginning = line.ends_with(b"\n");
            bytes += line.len() as u64;
        } else {
            let chunk = source.fill_buf()?;
            let count = chunk.len();
            if count == 0 {
                break;
            }
            dest.write_all(chunk)?;
            source.consume(count);
            bytes += count as u64;
        }
        if let Some(report) = progress {
            if bytes < total && last_report.elapsed() >= REPORT_INTERVAL {
                report(bytes, total);
                last_report = Instant::now();
            }
        }
    }
    Ok(bytes)
}

// Client stderr can echo SQL, paths or table contents. Return only error
// numbers and locally generated advice to the application.
fn diagnostic(stderr: &[u8], dumping: bool, postgres: bool) -> String {
    let text = String::from_utf8_lossy(stderr);
    if postgres && text.contains("restrict") {
        return format!("Blocked a client command. {PG_GUARD}");
    }
    let code = text.lines().find_map(|line| {
        let code = line
            .strip_prefix("ERROR:")
            .or_else(|| line.strip_prefix("ERROR "))?
            .split_whitespace()
            .next()?;
        (matches!(code.len(), 4 | 5)
            && code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        .then_some(code)
    });
    let hint = match code {
        Some("1064" | "42601") => "Check the SQL syntax and database dialect.",
        Some("1146" | "42P01") => "Check the table name.",
        Some("1054" | "42703") => "Check the column names.",
        Some("1062" | "23505") => "The value violates a unique constraint.",
        Some("1044" | "1142" | "42501") => "The project account lacks the required permission.",
        _ if dumping => "Could not export the database. Check client compatibility and free space.",
        _ => "Check the SQL, project permissions and installed database tools.",
    };
    match code {
        Some(code) => format!("Database error {code}. {hint}"),
        None => hint.into(),
    }
}
