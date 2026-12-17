//! A foreground Apache parent and a dedicated on-demand PHP-FPM pool.

use super::*;
use std::{
    os::unix::{fs::PermissionsExt, process::CommandExt},
    process::Child,
};
use tempfile::TempDir;

pub(super) const EXTRA_MODULES: &[&str] = &["unixd", "proxy", "proxy_fcgi"];

pub(super) fn module_dir(base: &Path) -> PathBuf {
    // Look beside the selected build first, including Homebrew and distro paths.
    [
        "modules",
        "lib/httpd/modules",
        "libexec/apache2",
        "lib/apache2/modules",
        "lib64/httpd/modules",
        "libexec/httpd",
    ]
    .into_iter()
    .map(|relative| base.join(relative))
    .find(|p| p.join("mod_proxy_fcgi.so").is_file())
    .unwrap_or_else(|| base.join("modules"))
}

pub(super) struct Pool {
    process: Process,
    // Keep this alive until the pool has finished.
    _socket_dir: TempDir,
}

impl Pool {
    pub(super) fn stop(&mut self) -> Result<(), String> {
        self.process.stop()
    }

    pub(super) fn is_running(&mut self) -> bool {
        self.process.is_running()
    }
}

pub(super) fn configure(
    conf: String,
    config: &WebConfig<'_>,
    work: &Path,
    session_name: &str,
    base: &Path,
    plan: Option<&Plan>,
    php_settings: &str,
) -> Result<(String, Pool), String> {
    let fpm = existing(
        config.fpm.ok_or("Select a PHP-FPM executable first.")?,
        "PHP-FPM",
    )?;
    let smtp_port = config.smtp_port;
    let dir = path(work)?;
    // UDS names are length-limited. A short 0700 private directory also protects
    // the FastCGI listener on systems that ignore Unix socket permissions.
    let socket_dir = tempfile::Builder::new()
        .prefix("liteamp-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .map_err(io_error)?;
    let socket = path(&socket_dir.path().join("php.sock"))?;
    let mail = match smtp_port {
        Some(port) => {
            // PHP invokes sendmail through a shell. Keep the app's installation
            // path out of that command, including spaces and metacharacters.
            let helper = socket_dir.path().join("sendmail");
            std::os::unix::fs::symlink(std::env::current_exe().map_err(io_error)?, &helper)
                .map_err(io_error)?;
            let helper = path(&helper)?;
            format!(r#"php_admin_value[sendmail_path] = "{helper} --liteamp-sendmail {port}""#)
        }
        None => "php_admin_value[disable_functions] = mail".into(),
    };
    let conf_file = work.join("fpm.conf");
    fs::write(
        &conf_file,
        format!(
            r#"
[global]
daemonize = no
error_log = "{dir}/error.log"
[liteamp]
listen = "{socket}"
listen.mode = 0600
pm = ondemand
pm.max_children = 4
pm.process_idle_timeout = 20s
security.limit_extensions = .php
php_admin_flag[log_errors] = on
php_admin_value[error_log] = "{dir}/error.log"
php_value[session.name] = {session_name}
php_value[session.save_path] = "{dir}/sessions"
{mail}
"#
        ),
    )
    .map_err(io_error)?;

    let mpm = path(&module_dir(base).join("mod_mpm_event.so"))?;
    let apache = format!(
        r#"{conf}
<IfModule !mpm_prefork_module>
  <IfModule !mpm_worker_module>
    <IfModule !mpm_event_module>
      LoadModule mpm_event_module "{mpm}"
    </IfModule>
  </IfModule>
</IfModule>
<IfModule mpm_event_module>
  StartServers 1
  ServerLimit 2
  ThreadsPerChild 8
  MinSpareThreads 2
  MaxSpareThreads 10
  MaxRequestWorkers 16
</IfModule>
GracefulShutdownTimeout 5
<FilesMatch "(?i)\.php$">
  SetHandler "proxy:unix:{socket}|fcgi://localhost/"
</FilesMatch>
"#
    );
    let mut cmd = command(&fpm, work, &work.join("error.log"))?;
    if let Some(plan) = plan {
        cmd.env("PHP_INI_SCAN_DIR", "")
            .arg("-c")
            .arg(plan.write(work)?);
    } else {
        cmd.env("XDEBUG_MODE", "off");
    }
    // Apply to this FPM instance at startup, before OPcache initializes.
    // All entries come from typed settings and contain no secrets.
    for setting in php_settings.lines() {
        cmd.arg("-d").arg(setting);
    }
    cmd.args(["-F", "-y"]).arg(&conf_file).arg("-p").arg(work);
    let pool = Pool {
        process: Process::start(&mut cmd, libc::SIGQUIT)?,
        _socket_dir: socket_dir,
    };
    Ok((apache, pool))
}

pub(super) struct Process {
    child: Child,
    signal: libc::c_int,
}

impl Process {
    pub(super) fn spawn(cmd: &mut Command) -> Result<Self, String> {
        Self::start(cmd, libc::SIGWINCH)
    }

    fn start(cmd: &mut Command, signal: libc::c_int) -> Result<Self, String> {
        let child = cmd.process_group(0).spawn().map_err(io_error)?;
        Ok(Self { child, signal })
    }

    pub(super) fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(super) fn stop(&mut self) -> Result<(), String> {
        if self.child.try_wait().map_err(io_error)?.is_some() {
            return Ok(());
        }
        let pid = self.child.id() as libc::pid_t;
        // SAFETY: Only signal the child that this supervisor still owns. An
        // unreaped child cannot have its PID reassigned during shutdown.
        unsafe { libc::kill(pid, self.signal) };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            if self.child.try_wait().map_err(io_error)?.is_some() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(40));
        }
        // SAFETY: This is still our child's private process group.
        if unsafe { libc::kill(-pid, libc::SIGKILL) } != 0 {
            self.child.kill().map_err(io_error)?;
        }
        self.child.wait().map_err(io_error)?;
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
