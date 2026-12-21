//! Each database is a user-mode child with its own LiteAMP data directory.
//! No host services, global option files, or existing database clusters are used.

use crate::database_options::{MysqlOptions, PostgresOptions};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

mod startup;
pub(crate) use startup::wait_for_port;
const INIT_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    MySql,
    Postgres,
}

pub struct DbConfig<'a> {
    pub engine: Engine,
    /// Require MariaDB for this MySQL-compatible slot instead of Oracle MySQL.
    pub mariadb: bool,
    /// Path to mysqld, mariadbd or postgres. Use companion tools from the same install.
    pub binary: &'a Path,
    pub work: &'a Path,
    pub port: u16,
    pub user: &'a str,
    pub database: &'a str,
    pub password: &'a str,
    pub admin_password: &'a str,
    pub mysql_options: MysqlOptions,
    pub postgres_options: PostgresOptions,
}

pub struct DbServer {
    child: Child,
    engine: Engine,
    #[cfg(windows)]
    mariadb: bool,
    data: PathBuf,
    control: Option<PathBuf>,
    shutdown_sent: bool,
    // Kept across both initialization and normal operation.
    lock: Option<File>,
}

fn io_error(error: io::Error) -> String {
    format!("Could not prepare the database. {error}")
}

// MySQL may upgrade metadata on startup. Allow forward patches on the same
// release series, but never reopen an upgraded data directory with older code.
fn mysql_release(marker: &str) -> Option<(&str, u32, u32, u32)> {
    let (engine, release) = marker.split_once('-')?;
    let mut parts = release.split('.');
    let version = (
        engine,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    let supported = match engine {
        "mysql" => version.1 >= 8,
        "mariadb" => (version.1, version.2) >= (10, 6),
        _ => false,
    };
    (parts.next().is_none() && supported).then_some(version)
}

pub(crate) fn compatible_runtime(previous: &str, current: &str) -> bool {
    match (mysql_release(previous), mysql_release(current)) {
        (Some((e, a, b, old)), Some((f, x, y, new))) => (e, a, b) == (f, x, y) && old <= new,
        _ => current.starts_with("postgres-") && previous == current,
    }
}

pub(crate) fn command(executable: &Path, directory: &Path) -> Command {
    let mut cmd = Command::new(executable);
    cmd.current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // In particular, PGHOSTADDR and PGSERVICE can override connection routing.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("PG") || name.starts_with("MYSQL") || name.starts_with("MARIADB") {
            cmd.env_remove(key);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    cmd
}

// Some distributions install the server in sbin and clients in the adjacent bin.
pub(crate) fn sibling(binary: &Path, name: &str) -> Result<PathBuf, String> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let dir = binary.parent().ok_or("Invalid database executable path.")?;
    let mut path = dir.join(&file);
    if !path.is_file() && dir.ends_with("sbin") {
        path = dir.parent().unwrap().join("bin").join(&file);
    }
    if !path.is_file() {
        return Err(format!(
            "Missing {file}. Select a complete database installation."
        ));
    }
    Ok(path)
}

// Client programs need a password file. NamedTempFile is mode 0600 on Unix
// and lives in the user's private app directory on Windows. Drop removes it.
pub(crate) fn private_file(work: &Path, contents: &str) -> Result<tempfile::NamedTempFile, String> {
    let mut file = tempfile::Builder::new()
        .prefix(".auth-")
        .tempfile_in(work)
        .map_err(io_error)?;
    file.write_all(contents.as_bytes()).map_err(io_error)?;
    file.flush().map_err(io_error)?;
    Ok(file)
}

impl DbConfig<'_> {
    fn mysql_client(&self) -> Result<PathBuf, String> {
        sibling(self.binary, if self.mariadb { "mariadb" } else { "mysql" })
    }

    fn validate(&self) -> Result<(), String> {
        if !self.binary.is_absolute() || !self.binary.is_file() || !self.work.is_absolute() {
            return Err("Choose an installed database server executable.".into());
        }
        if self.port < 1024 {
            return Err("Choose a database port between 1024 and 65535.".into());
        }
        // Only internally generated, simple identifiers and secrets are accepted.
        // This keeps SQL, MySQL options and pgpass quoting unambiguous.
        for id in [self.user, self.database] {
            if !id.starts_with(|ch: char| ch.is_ascii_lowercase())
                || id.len() > 32
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                return Err("Invalid project database identifier.".into());
            }
        }
        for secret in [self.password, self.admin_password] {
            if secret.len() < 16
                || secret.len() > 128
                || !secret.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return Err("Invalid generated database credential.".into());
            }
        }
        if self.password == self.admin_password {
            return Err("Use separate application and administrator credentials.".into());
        }
        match self.engine {
            Engine::MySql => self.mysql_options.validate(),
            Engine::Postgres => self.postgres_options.validate(),
        }
    }

    fn version(&self) -> Result<String, String> {
        let mut cmd = command(self.binary, self.work);
        if self.engine == Engine::MySql {
            cmd.arg("--no-defaults");
        }
        // A server's --version response is one short line. Close the parent
        // writer before reading and bound a helper that never returns.
        let (reader, writer) = io::pipe().map_err(io_error)?;
        startup::helper(
            cmd.arg("--version").stdout(writer),
            "Database version check",
            Duration::from_secs(10),
        )?;
        drop(cmd);
        let mut output = Vec::new();
        reader
            .take(4096)
            .read_to_end(&mut output)
            .map_err(io_error)?;
        let text = String::from_utf8_lossy(&output);
        let version = match self.engine {
            Engine::MySql => text
                .split_once("Ver ")
                .and_then(|(_, rest)| rest.split_whitespace().next()),
            Engine::Postgres if text.contains("PostgreSQL") => text.split_whitespace().nth(2),
            _ => None,
        }
        .ok_or("Could not identify the server version. Choose MySQL 8+, MariaDB 10.6+ or PostgreSQL 14+.")?;
        let major = version
            .split('.')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or_default();
        match self.engine {
            Engine::MySql => {
                if self.mariadb != version.contains("MariaDB") {
                    return Err("The executable does not match this project's database engine. Check the MySQL and MariaDB paths in Settings.".into());
                }
                let family = if self.mariadb { "mariadb" } else { "mysql" };
                let marker = format!("{family}-{}", version.split('-').next().unwrap());
                mysql_release(&marker).ok_or("Use MySQL 8+ or MariaDB 10.6+.")?;
                Ok(marker)
            }
            Engine::Postgres if major >= 14 => Ok(format!("postgres-{major}")),
            _ => Err("Use PostgreSQL 14 or later.".into()),
        }
    }

    fn mysql_base(&self) -> Result<PathBuf, String> {
        // A Homebrew prefix may contain symlinks to several package roots.
        // Use the server's actual support files for both install and startup.
        #[cfg(unix)]
        let binary = fs::canonicalize(self.binary).map_err(io_error)?;
        #[cfg(windows)]
        let binary = self.binary;
        binary
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .ok_or_else(|| "Invalid database installation path.".into())
    }

    fn mysql_command(&self, data: &Path, opts: MysqlOptions) -> Result<Command, String> {
        let base = self.mysql_base()?;
        let mut cmd = command(self.binary, self.work);
        cmd.arg("--no-defaults")
            .arg(format!("--basedir={}", base.display()))
            .arg(format!("--datadir={}", data.display()))
            .arg(format!("--port={}", self.port))
            .arg(format!(
                "--innodb-buffer-pool-size={}M",
                opts.buffer_pool_mb
            ))
            .arg(format!("--max-connections={}", opts.max_connections))
            .arg(format!("--max-allowed-packet={}M", opts.max_packet_mb))
            .arg(format!("--wait-timeout={}", opts.wait_timeout_sec))
            .arg(format!(
                "--slow-query-log={}",
                u8::from(opts.slow_query_log)
            ))
            .arg("--slow-query-log-file=slow.log")
            .arg(format!(
                "--long-query-time={}.{:03}",
                opts.long_query_ms / 1000,
                opts.long_query_ms % 1000,
            ))
            .args([
                "--bind-address=127.0.0.1",
                "--skip-name-resolve",
                "--skip-log-bin",
                "--performance-schema=OFF",
                "--pid-file=liteamp.pid",
            ]);
        if self.mariadb {
            // MariaDB interprets NULL as a directory name. The application user
            // has no FILE privilege and the client cannot use LOCAL INFILE.
            cmd.arg("--local-infile=0")
                .arg(format!("--secure-file-priv={}", self.work.display()));
        } else {
            cmd.args([
                "--mysqlx=0",
                "--secure-file-priv=NULL",
                "--persisted-globals-load=OFF",
            ]);
            #[cfg(windows)]
            cmd.arg("--no-monitor");
        }
        // Keep the server PID identical to our process handle, including on Windows.
        #[cfg(windows)]
        cmd.arg("--console");
        #[cfg(unix)]
        cmd.arg("--socket=liteamp.sock");
        Ok(cmd)
    }

    fn postgres_command(&self, data: &Path) -> Result<Command, String> {
        let opts = self.postgres_options;
        let mut cmd = command(self.binary, self.work);
        cmd.arg("-D")
            .arg(data)
            .args(["-h", "127.0.0.1", "-p", &self.port.to_string()]);
        cmd.args([
            "-c",
            "unix_socket_directories=",
            "-c",
            "log_min_error_statement=panic",
        ]);
        for setting in [
            format!("shared_buffers={}MB", opts.shared_buffers_mb),
            format!("max_connections={}", opts.max_connections),
            format!("work_mem={}MB", opts.work_mem_mb),
            format!("maintenance_work_mem={}MB", opts.maintenance_work_mem_mb),
            format!("statement_timeout={}", opts.statement_timeout_ms),
            format!("log_min_duration_statement={}", opts.slow_query_ms),
        ] {
            cmd.arg("-c").arg(setting);
        }
        if opts.slow_query_ms >= 0 {
            // Keep the standard PostgreSQL log in this project's private data
            // directory, without requiring a separate log collector process.
            let mut log = OpenOptions::new();
            log.append(true).create(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                log.mode(0o600);
            }
            cmd.stderr(log.open(data.join("slow.log")).map_err(io_error)?);
        }
        Ok(cmd)
    }

    fn init_mariadb(&self, data: &Path) -> Result<std::process::ExitStatus, String> {
        let mut install = command(&sibling(self.binary, "mariadb-install-db")?, self.work);
        // Windows has its own installer. Without --service it only creates
        // system tables in staging. Do not pass a password on the command line.
        #[cfg(unix)]
        install
            .args([
                "--no-defaults",
                "--auth-root-authentication-method=normal",
                "--skip-test-db",
            ])
            .arg(format!("--basedir={}", self.mysql_base()?.display()));
        let status = startup::helper(
            install.arg(format!("--datadir={}", data.display())),
            "MariaDB initialization",
            INIT_TIMEOUT,
        )?;
        if !status.success() {
            return Ok(status);
        }
        // Revoke anonymous and network root accounts, set a private root
        // password and grant project privileges before opening any listener.
        // Bootstrap errors discard staging and are never logged with the SQL.
        let sql = format!(
            "DELETE FROM mysql.global_priv WHERE User = '' OR (User='root' AND Host <> 'localhost');\n\
             DELETE FROM mysql.db WHERE User = '';\n\
             DROP DATABASE IF EXISTS test;\n\
             FLUSH PRIVILEGES;\n{}",
            self.mysql_setup()
        );
        // The fixed SQL and validated identifiers/secrets fit in the pipe
        // before launch. No credentials go to disk or process arguments.
        let (reader, mut writer) = io::pipe().map_err(io_error)?;
        writer.write_all(sql.as_bytes()).map_err(io_error)?;
        drop(writer);
        startup::helper(
            self.mysql_command(data, MysqlOptions::default())?
                .args(["--bootstrap", "--skip-networking"])
                .stdin(reader),
            "MariaDB account setup",
            INIT_TIMEOUT,
        )
    }

    fn init(&self, data: &Path, version: &str) -> Result<(), String> {
        if data.try_exists().map_err(io_error)? {
            if !data.symlink_metadata().map_err(io_error)?.is_dir()
                || !fs::read_to_string(data.join(".liteamp-runtime"))
                    .is_ok_and(|old| compatible_runtime(&old, version))
            {
                return Err(format!("An existing data directory does not match {version}. Select its original runtime or restore a backup into a new project. {}", data.display()));
            }
            return Ok(());
        }
        // An interrupted initialization cannot be mistaken for a usable cluster.
        let staging = tempfile::Builder::new()
            .prefix("init-")
            .tempdir_in(self.work)
            .map_err(io_error)?;
        let status = match self.engine {
            Engine::MySql if self.mariadb => self.init_mariadb(staging.path())?,
            Engine::MySql => {
                // --initialize generates an expired random root password. Do not
                // forward the initialization output, which contains that secret.
                startup::helper(
                    self.mysql_command(staging.path(), MysqlOptions::default())?
                        .arg("--initialize"),
                    "MySQL initialization",
                    INIT_TIMEOUT,
                )?
            }
            Engine::Postgres => {
                let secret = private_file(self.work, self.admin_password)?;
                startup::helper(
                    command(&sibling(self.binary, "initdb")?, self.work)
                        .arg("-D")
                        .arg(staging.path())
                        .arg("--pwfile")
                        .arg(secret.path())
                        .args([
                            "--username=liteamp_admin",
                            "--encoding=UTF8",
                            "--locale=C",
                            "--auth-host=scram-sha-256",
                            "--auth-local=scram-sha-256",
                        ]),
                    "PostgreSQL initialization",
                    INIT_TIMEOUT,
                )?
            }
        };
        if !status.success() {
            return Err(format!("Database initialization failed ({status}). Check the runtime, available space and write permissions in {}.", self.work.display()));
        }
        fs::write(staging.path().join(".liteamp-runtime"), version).map_err(io_error)?;
        fs::rename(staging.path(), data).map_err(io_error)?;
        Ok(())
    }

    fn mysql_setup(&self) -> String {
        // --init-file is passed only on the first normal startup, after
        // --initialize. The administrator is never exposed to the PHP project.
        let mut sql = format!(
            "ALTER USER 'root'@'localhost' IDENTIFIED BY '{}';\n\
             CREATE DATABASE IF NOT EXISTS {} CHARACTER SET utf8mb4;\n\
             CREATE USER IF NOT EXISTS '{}'@'127.0.0.1' IDENTIFIED BY '{}';\n\
             GRANT ALL PRIVILEGES ON `{}`.* TO '{}'@'127.0.0.1';\n",
            self.admin_password,
            self.database,
            self.user,
            self.password,
            // In a GRANT pattern an unescaped underscore matches any character.
            self.database.replace('_', "\\_"),
            self.user
        );
        // Never include the initial account setup in the slow log, even when
        // the project wants to log queries with a zero-millisecond threshold.
        if !self.mariadb && self.mysql_options.slow_query_log {
            sql.push_str("SET GLOBAL slow_query_log = ON;\n");
        }
        sql
    }

    fn postgres_setup(&self) -> String {
        format!(
            "SELECT 'CREATE ROLE {} LOGIN PASSWORD ''{}''' WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = '{}') \\gexec\n\
             SELECT 'CREATE DATABASE {} OWNER {}' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = '{}') \\gexec\n\
             REVOKE CONNECT ON DATABASE postgres FROM PUBLIC;\n\
             REVOKE CONNECT ON DATABASE template1 FROM PUBLIC;\n",
            self.user, self.password, self.user, self.database, self.user, self.database
        )
    }

    /// No SQL or passwords in command line arguments, diagnostics or the environment.
    fn query(&self, admin: bool, sql: &str) -> Result<String, String> {
        let (user, password, db) = if admin {
            ("liteamp_admin", self.admin_password, "postgres")
        } else {
            (self.user, self.password, self.database)
        };
        let mut cmd;
        let secret;
        match self.engine {
            Engine::MySql => {
                secret = private_file(self.work, &format!("[client]\npassword={password}\n"))?;
                cmd = command(&self.mysql_client()?, self.work);
                cmd.arg(format!("--defaults-file={}", secret.path().display()))
                    .env("MYSQL_TEST_LOGIN_FILE", self.work.join(".no-login-file"))
                    .arg(format!("--port={}", self.port))
                    .arg(format!("--user={user}"))
                    .args([
                        "--protocol=TCP",
                        "--connect-timeout=2",
                        "--batch",
                        "--skip-column-names",
                        "--raw",
                    ]);
            }
            Engine::Postgres => {
                secret = private_file(
                    self.work,
                    &format!("127.0.0.1:{}:{db}:{user}:{password}\n", self.port),
                )?;
                cmd = command(&sibling(self.binary, "psql")?, self.work);
                cmd.env("PGPASSFILE", secret.path())
                    .env("PGCONNECT_TIMEOUT", "2")
                    .args(["-p", &self.port.to_string(), "-U", user])
                    .args(["-X", "-w", "-t", "-A", "-q", "-v", "ON_ERROR_STOP=1"]);
                if admin {
                    // This session provisions the role and contains a password.
                    cmd.env(
                        "PGOPTIONS",
                        "-c statement_timeout=5000 -c log_min_duration_statement=-1",
                    );
                }
            }
        }
        let mut proc = cmd
            .args(["-h", "127.0.0.1", db])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(io_error)?;
        let result = proc.stdin.take().unwrap().write_all(sql.as_bytes());
        let output = startup::client_output(proc, Duration::from_secs(10))?;
        result.map_err(io_error)?;
        if !output.status.success() {
            return Err("Could not authenticate or query the project database. Check the original credentials and matching client tools.".into());
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

impl DbServer {
    #[cfg(test)]
    pub(crate) fn test_child(child: Child, lock: Option<File>) -> Self {
        Self {
            child,
            engine: Engine::MySql,
            #[cfg(windows)]
            mariadb: false,
            data: PathBuf::new(),
            control: None,
            lock,
            // The Windows fixture has no named shutdown event. On Unix the
            // stand-in is already shutting down, so do not signal it again.
            shutdown_sent: cfg!(unix),
        }
    }

    pub fn start(config: DbConfig<'_>) -> Result<Self, String> {
        let mut slot = None;
        match Self::stage(config, &mut slot) {
            Ok(()) => Ok(slot.unwrap()),
            Err(reason) => Err(match slot {
                Some(server) => server.failed_start(reason),
                None => reason,
            }),
        }
    }

    // Give the workspace ownership of the child immediately, before readiness
    // checks can fail. A sibling service failing later uses the same rollback.
    pub(crate) fn stage(config: DbConfig<'_>, slot: &mut Option<Self>) -> Result<(), String> {
        config.validate()?;
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, config.port));
        let reservation = startup::reserve("Database", config.port, Duration::ZERO)?;
        fs::create_dir_all(config.work).map_err(io_error)?;
        if !config.work.symlink_metadata().map_err(io_error)?.is_dir() {
            return Err("The private database directory must not be a symbolic link.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(config.work, fs::Permissions::from_mode(0o700))
                .map_err(io_error)?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(config.work.join("instance.lock"))
            .map_err(io_error)?;
        fs2::FileExt::try_lock_exclusive(&lock).map_err(|_| {
            "Another LiteAMP process is using this project's database or it is still shutting down. Wait for it to stop before retrying."
        })?;
        let control = match config.engine {
            Engine::MySql => {
                config.mysql_client()?;
                None
            }
            Engine::Postgres => {
                sibling(config.binary, "psql")?;
                Some(sibling(config.binary, "pg_ctl")?)
            }
        };
        let data = config.work.join("data");
        let version = config.version()?;
        config.init(&data, &version)?;
        let marker = data.join(".liteamp-runtime");
        let upgrading = fs::read_to_string(&marker).map_err(io_error)? != version;
        let ready = data.join(".liteamp-ready");
        let setup = !ready.try_exists().map_err(io_error)?;
        let init_file;
        let mut cmd = match config.engine {
            Engine::MySql => {
                let setup = setup && !config.mariadb;
                let mut opts = config.mysql_options;
                if setup {
                    opts.slow_query_log = false;
                }
                let mut cmd = config.mysql_command(&data, opts)?;
                if setup {
                    init_file = private_file(config.work, &config.mysql_setup())?;
                    cmd.arg(format!("--init-file={}", init_file.path().display()));
                }
                cmd
            }
            Engine::Postgres => config.postgres_command(&data)?,
        };
        drop(reservation);
        let server = slot.insert(Self {
            engine: config.engine,
            #[cfg(windows)]
            mariadb: config.mariadb,
            data,
            child: cmd.spawn().map_err(io_error)?,
            control,
            shutdown_sent: false,
            lock: Some(lock),
        });
        server.await_ready(addr, setup)?;
        if upgrading {
            private_file(config.work, &version)?
                .persist(marker)
                .map_err(|e| io_error(e.error))?;
        }
        if setup && config.engine == Engine::Postgres {
            config.query(true, &config.postgres_setup())?;
        }
        if config.query(false, "SELECT 1;\n")? != "1" {
            return Err("The database did not return the expected result.".into());
        }
        if setup {
            fs::write(ready, []).map_err(io_error)?;
        }
        Ok(())
    }

    fn owns_pid(&self, require_ready: bool) -> bool {
        let name = if self.engine == Engine::MySql {
            "liteamp.pid"
        } else {
            "postmaster.pid"
        };
        // postmaster.pid can contain a path encoded in the local system code page.
        let Ok(bytes) = fs::read(self.data.join(name)) else {
            return false;
        };
        let text = String::from_utf8_lossy(&bytes);
        let pid = text
            .lines()
            .next()
            .and_then(|line| line.parse::<u32>().ok());
        // A PostgreSQL listener may already exist while crash recovery is in progress.
        pid == Some(self.child.id())
            && (!require_ready
                || self.engine == Engine::MySql
                || text.lines().nth(7).is_some_and(|s| s.trim() == "ready"))
    }

    pub fn is_running(&mut self) -> bool {
        // An OS error does not confirm shutdown or permit releasing the lock.
        !matches!(self.child.try_wait(), Ok(Some(_)))
    }

    pub(crate) fn request_stop(&mut self) -> Result<(), String> {
        if self.shutdown_sent || self.child.try_wait().map_err(io_error)?.is_some() {
            return Ok(());
        }
        if let Some(control) = &self.control {
            if !self.owns_pid(false) {
                return Err(
                    "PostgreSQL ownership could not be verified. No shutdown request was sent."
                        .into(),
                );
            }
            let status = startup::helper(
                command(control, &self.data)
                    .arg("stop")
                    .arg("-D")
                    .arg(&self.data)
                    .args(["-m", "fast", "-W"]),
                "PostgreSQL shutdown request",
                Duration::from_secs(5),
            )?;
            if !status.success() && self.is_running() {
                return Err(format!(
                    "PostgreSQL shutdown failed ({status}). Wait and retry."
                ));
            }
        } else {
            self.stop_mysql()?;
        }
        self.shutdown_sent = true;
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.request_stop()?;
        let start = Instant::now();
        while self.is_running() {
            if start.elapsed() > Duration::from_secs(20) {
                return Err("The database is still shutting down. Wait and retry.".into());
            }
            thread::sleep(Duration::from_millis(50));
        }
        self.lock.take();
        Ok(())
    }

    #[cfg(unix)]
    fn stop_mysql(&self) -> Result<(), String> {
        // SIGTERM requests a standard MySQL shutdown. An unreaped child keeps its PID.
        if unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) } == 0 {
            Ok(())
        } else {
            Err(io_error(io::Error::last_os_error()))
        }
    }

    #[cfg(windows)]
    fn stop_mysql(&self) -> Result<(), String> {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE},
        };
        // --no-monitor gives this mysqld its own shutdown event, keyed by the
        // live child handle's PID. This never targets a localhost service by port.
        // The two engines use different, case-sensitive Windows event names.
        let prefix = if self.mariadb { "MySQL" } else { "MYSQL" };
        let name: Vec<_> = format!("{prefix}Shutdown{}\0", self.child.id())
            .encode_utf16()
            .collect();
        unsafe {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
            if event.is_null() {
                return Err(io_error(io::Error::last_os_error()));
            }
            let ok = SetEvent(event);
            CloseHandle(event);
            if ok == 0 {
                return Err("Could not signal the private MySQL process.".into());
            }
        }
        Ok(())
    }
}

impl Drop for DbServer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use uuid::Uuid;

    fn secrets() -> (String, String) {
        (
            Uuid::new_v4().simple().to_string(),
            Uuid::new_v4().simple().to_string(),
        )
    }

    fn free_port() -> u16 {
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn permits_only_compatible_patches() {
        assert!(compatible_runtime("mysql-26.10.0", "mysql-26.10.1"));
        assert!(compatible_runtime("mysql-9.7.4", "mysql-9.7.10"));
        assert!(compatible_runtime("mariadb-11.8.2", "mariadb-11.8.10"));
        assert!(!compatible_runtime("mariadb-11.8.10", "mariadb-11.8.2"));
        assert!(!compatible_runtime("mariadb-11.8.10", "mysql-11.8.10"));
        assert!(!compatible_runtime("mysql-11.8.10", "mariadb-11.8.10"));
        assert!(!compatible_runtime("mysql-9.7.10", "mysql-9.7.4"));
        assert!(!compatible_runtime("mysql-9.7.4", "mysql-26.10.0"));
        assert!(!compatible_runtime("mysql-9.6.0", "mysql-9.7.0"));
        assert!(compatible_runtime("postgres-18", "postgres-18"));
        assert!(!compatible_runtime("postgres-17", "postgres-18"));
        assert!(!compatible_runtime("mysql-ignored", "mysql-ignored"));
    }

    #[test]
    fn rejects_untrusted_options_and_reserved_ports() {
        let scratch = tempfile::tempdir().unwrap();
        let (password, admin_password) = secrets();
        let mut config = DbConfig {
            engine: Engine::MySql,
            mariadb: false,
            binary: &std::env::current_exe().unwrap(),
            work: scratch.path(),
            port: 3307,
            user: "liteamp",
            database: "liteamp_aa",
            password: &password,
            admin_password: &admin_password,
            mysql_options: MysqlOptions::default(),
            postgres_options: PostgresOptions::default(),
        };
        assert!(config.validate().is_ok());
        config.mysql_options.long_query_ms = 1007;
        let cmd = config
            .mysql_command(scratch.path(), config.mysql_options)
            .unwrap();
        assert!(cmd.get_args().any(|arg| arg == "--long-query-time=1.007"));
        config.mysql_options.max_connections = 501;
        assert!(config.validate().is_err());
        config.mysql_options = MysqlOptions::default();
        config.engine = Engine::Postgres;
        config.postgres_options.slow_query_ms = -2;
        assert!(config.validate().is_err());
        config.postgres_options = PostgresOptions::default();
        config.database = "x; SELECT 1";
        assert!(config.validate().is_err());
        config.database = "liteamp_aa";
        config.password = "embedded'quote00000";
        assert!(config.validate().is_err());
        config.password = &password;
        config.port = 82;
        assert!(config.validate().is_err());
    }

    #[test]
    fn refuses_to_initialize_unmanaged_data() {
        let scratch = tempfile::tempdir().unwrap();
        let data = scratch.path().join("data");
        fs::create_dir(&data).unwrap();
        let file = data.join("existing");
        fs::write(&file, "keep").unwrap();
        let (password, admin_password) = secrets();
        let config = DbConfig {
            engine: Engine::Postgres,
            mariadb: false,
            binary: &std::env::current_exe().unwrap(),
            work: scratch.path(),
            port: free_port(),
            user: "liteamp",
            database: "liteamp_aa",
            password: &password,
            admin_password: &admin_password,
            mysql_options: MysqlOptions::default(),
            postgres_options: PostgresOptions::default(),
        };
        assert!(config.init(&data, "postgres-17").is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "keep");
    }

    #[test]
    fn mysql_round_trip() {
        round_trip(Engine::MySql, "LITEAMP_MYSQLD")
    }

    #[test]
    fn mariadb_round_trip() {
        round_trip(Engine::MySql, "LITEAMP_MARIADBD")
    }

    #[test]
    fn postgres_round_trip() {
        round_trip(Engine::Postgres, "LITEAMP_POSTGRES")
    }

    fn round_trip(engine: Engine, name: &str) {
        let Some(bin) = std::env::var_os(name) else {
            return;
        };
        let scratch = tempfile::Builder::new()
            .prefix("LiteAMP DB ")
            .tempdir()
            .unwrap();
        let (password, admin_password) = secrets();
        let port = free_port();
        let config = || DbConfig {
            engine,
            mariadb: name == "LITEAMP_MARIADBD",
            binary: Path::new(&bin),
            work: scratch.path(),
            port,
            user: "liteamp",
            database: "liteamp_aac081",
            password: &password,
            admin_password: &admin_password,
            mysql_options: MysqlOptions::default(),
            postgres_options: PostgresOptions::default(),
        };
        let mut first = config();
        first.mysql_options = MysqlOptions {
            max_connections: 45,
            buffer_pool_mb: 64,
            max_packet_mb: 12,
            wait_timeout_sec: 127,
            slow_query_log: true,
            long_query_ms: 0,
        };
        first.postgres_options = PostgresOptions {
            max_connections: 45,
            shared_buffers_mb: 64,
            work_mem_mb: 9,
            maintenance_work_mem_mb: 40,
            statement_timeout_ms: 6543,
            slow_query_ms: 0,
        };
        let (settings, custom, defaults, probe) = match engine {
            Engine::MySql => (
                "SELECT CONCAT_WS(',', @@max_connections, @@innodb_buffer_pool_size DIV 1048576, \
                 @@max_allowed_packet DIV 1048576, @@wait_timeout, @@slow_query_log + 0, \
                 ROUND(@@long_query_time * 1000));\n",
                "45,64,12,127,1,0",
                "32,32,64,28800,0,10000",
                "SELECT SLEEP(0.025) AS liteamp_slow_probe;\n",
            ),
            Engine::Postgres => (
                "SELECT concat_ws(',', current_setting('max_connections'), \
                 pg_size_bytes(current_setting('shared_buffers')) / 1048576, \
                 pg_size_bytes(current_setting('work_mem')) / 1048576, \
                 pg_size_bytes(current_setting('maintenance_work_mem')) / 1048576, \
                 (SELECT setting FROM pg_settings WHERE name = 'statement_timeout'), \
                 (SELECT setting FROM pg_settings WHERE name = 'log_min_duration_statement'));\n",
                "45,64,9,40,6543,0",
                "32,32,4,64,0,-1",
                "SELECT pg_sleep(0.025) AS liteamp_slow_probe;\n",
            ),
        };
        let mut server = DbServer::start(first).unwrap();
        assert!(server.is_running());
        assert!(DbServer::start(config()).is_err());
        if config().mariadb {
            let mut wrong_engine = config();
            wrong_engine.mariadb = false;
            assert!(wrong_engine.version().is_err());
            assert!(config()
                .query(false, "SELECT * FROM mysql.global_priv;\n")
                .is_err());
            for user in ["root", "anonymous_test"] {
                let status = command(&config().mysql_client().unwrap(), scratch.path())
                    .args(["--no-defaults", "--protocol=TCP", "--host=127.0.0.1"])
                    .arg(format!("--port={port}"))
                    .arg(format!("--user={user}"))
                    .arg("--execute=SELECT 1")
                    .status()
                    .unwrap();
                assert!(!status.success(), "Passwordless {user} must be disabled");
            }
        }
        assert_eq!(config().query(false, settings).unwrap(), custom);
        config().query(false, probe).unwrap();
        config().query(false,
            "CREATE TABLE round_trip(id INTEGER PRIMARY KEY);\nINSERT INTO round_trip VALUES(17);\n"
        ).unwrap();
        // A project role cannot create other databases, even with a similar name.
        assert!(config()
            .query(false, "CREATE DATABASE liteampxaac081;\n")
            .is_err());
        server.stop().unwrap();
        assert!(!server.is_running());
        server.stop().unwrap();
        let log = scratch.path().join("data/slow.log");
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains("liteamp_slow_probe"));
        assert!(!text.contains(&password) && !text.contains(&admin_password));
        let restarted = DbServer::start(config()).unwrap();
        drop(server);
        assert_eq!(config().query(false, settings).unwrap(), defaults);
        assert_eq!(
            config()
                .query(false, "SELECT id FROM round_trip;\n")
                .unwrap(),
            "17"
        );
        drop(restarted);
        assert!(fs::read_to_string(&log).unwrap() == text);

        // Existing projects enable logging directly at startup. A fractional
        // second threshold must retain all three digits of millisecond precision.
        let mut tuned = config();
        tuned.mysql_options.slow_query_log = true;
        tuned.mysql_options.long_query_ms = 1007;
        tuned.postgres_options.slow_query_ms = 1007;
        let adjusted = DbServer::start(tuned).unwrap();
        let expected = match engine {
            Engine::MySql => "32,32,64,28800,1,1007",
            Engine::Postgres => "32,32,4,64,0,1007",
        };
        assert_eq!(config().query(false, settings).unwrap(), expected);
        drop(adjusted);
        assert!(fs::read_to_string(log)
            .unwrap()
            .contains("liteamp_slow_probe"));
        if engine == Engine::MySql {
            // Simulate a power loss only in this test's disposable cluster.
            // Keep the stale PID and recovery files exactly as the server left them.
            let mut crashed = DbServer::start(config()).unwrap();
            config()
                .query(false, "INSERT INTO round_trip VALUES(23);\n")
                .unwrap();
            crashed.child.kill().unwrap();
            crashed.child.wait().unwrap();
            drop(crashed);
            wait_for_port("Test database", port).unwrap();
            let recovered = DbServer::start(config()).unwrap();
            assert_eq!(
                config()
                    .query(false, "SELECT SUM(id) FROM round_trip;\n")
                    .unwrap(),
                "40"
            );
            drop(recovered);
        }
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
        assert!(!fs::read_dir(scratch.path()).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".auth-")));
    }
}
