//! Apache's WinNT MPM runs a parent process with a worker underneath it.
//! Use its shutdown event for normal exits and a private job for crash cleanup.

use super::*;
use std::{
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::Child,
    ptr::null,
};
use windows_sys::Win32::System::{
    JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    },
    Threading::{OpenEventW, SetEvent, CREATE_NO_WINDOW, EVENT_MODIFY_STATE},
};

// Windows allows a loopback bind to shadow some wildcard listeners, including
// Apache instances using SO_REUSEADDR. Don't divert their loopback traffic.
pub(crate) fn loopback_occupied(port: u16) -> bool {
    loopback_listeners().contains(&port)
}

pub(crate) fn loopback_listeners() -> Vec<u16> {
    use std::mem::{offset_of, size_of};
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
        NetworkManagement::IpHelper::{
            GetTcpTable, MIB_TCPROW_LH, MIB_TCPTABLE, MIB_TCP_STATE_LISTEN,
        },
    };
    let mut bytes = 32 * 1024u32;
    for _ in 0..3 {
        let mut table =
            vec![MIB_TCPTABLE::default(); (bytes as usize).div_ceil(size_of::<MIB_TCPTABLE>())];
        // SAFETY: Naturally aligned buffer with at least 'bytes' writable
        // bytes. Windows reports the required size if the buffer is short.
        let status = unsafe { GetTcpTable(table.as_mut_ptr(), &mut bytes, 0) };
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if status != NO_ERROR {
            break;
        }
        const START: usize = offset_of!(MIB_TCPTABLE, table);
        let capacity =
            (std::mem::size_of_val(table.as_slice()) - START) / size_of::<MIB_TCPROW_LH>();
        let count = (table[0].dwNumEntries as usize).min(capacity);
        // SAFETY: GetTcpTable stores a variable-length array starting at
        // MIB_TCPTABLE.table. Its length is bounded by our aligned allocation.
        let rows = unsafe {
            std::slice::from_raw_parts(
                table.as_ptr().byte_add(START).cast::<MIB_TCPROW_LH>(),
                count,
            )
        };
        return rows
            .iter()
            .filter_map(|row| {
                // SAFETY: The union contains the documented integer TCP state.
                let state = unsafe { row.Anonymous.State };
                (state == MIB_TCP_STATE_LISTEN
                    && (row.dwLocalAddr == 0
                        || row.dwLocalAddr.to_ne_bytes() == Ipv4Addr::LOCALHOST.octets()))
                .then(|| u16::from_be(row.dwLocalPort as u16))
            })
            .collect();
    }
    // Keep the actual bind check as a fallback if the TCP table is unavailable.
    Vec::new()
}

pub(super) const EXTRA_MODULES: &[&str] = &[];

pub(super) fn module_dir(base: &Path) -> PathBuf {
    base.join("modules")
}

pub(super) fn configure(
    conf: String,
    php: &Path,
    work: &Path,
    session_name: &str,
    config: &WebConfig<'_>,
    php_settings: &str,
    plan: Option<&Plan>,
) -> Result<String, String> {
    let major = crate::php_versions::windows_php_major(php).ok_or(
        "Choose a folder with one thread-safe PHP build and its matching Apache 2.4 module.",
    )?;
    let module = match major {
        5 => "php5_module",
        7 => "php7_module",
        _ => "php_module",
    };
    write_ini(
        php,
        work,
        session_name,
        config.smtp_port,
        php_settings,
        config.php_options.opcache,
        plan,
    )?;
    let php = path(php)?;
    let dir = path(work)?;
    Ok(format!(
        r#"{conf}
ThreadsPerChild 16
LoadFile "{php}/php{major}ts.dll"
LoadModule {module} "{php}/php{major}apache2_4.dll"
PHPIniDir "{dir}"
<FilesMatch "(?i)\.php$">
  SetHandler application/x-httpd-php
</FilesMatch>
"#
    ))
}

pub(crate) fn terminal_ini(
    php: &Path,
    work: &Path,
    id: &str,
    options: PhpOptions,
    plan: Option<&Plan>,
) -> Result<(), String> {
    let dir = existing(php, "PHP executable")?;
    let php = dir.parent().ok_or("Invalid PHP path.")?;
    fs::create_dir_all(work.join("sessions")).map_err(io_error)?;
    write_ini(
        php,
        work,
        &session_cookie(id),
        None,
        &options.directives(false),
        options.opcache,
        plan,
    )
}

fn write_ini(
    php: &Path,
    work: &Path,
    session_name: &str,
    smtp_port: Option<u16>,
    php_settings: &str,
    opcache: bool,
    plan: Option<&Plan>,
) -> Result<(), String> {
    crate::php_versions::check_legacy_runtime(php)?;
    let extension_dir = php.join("ext");
    let mut extensions = plan.map_or_else(|| extension_ini(&extension_dir), |p| p.ini.clone());
    // PHP 8.5+ includes OPcache in the runtime. Earlier Windows packages
    // supply a separate Zend extension beside the regular PHP extensions.
    if plan.is_none() && opcache && extension_dir.join("php_opcache.dll").is_file() {
        extensions.push_str("zend_extension=php_opcache.dll\n");
    }
    let php = path(php)?;
    let dir = path(work)?;
    let mail = match smtp_port {
        Some(port) => format!("SMTP=127.0.0.1\nsmtp_port={port}\nsendmail_from=liteamp@localhost"),
        None => "disable_functions=mail".into(),
    };
    let ini = format!(
        r#"[PHP]
extension_dir="{php}/ext"
{extensions}
date.timezone=UTC
expose_php=Off
log_errors=On
error_log="{dir}/error.log"
{php_settings}
opcache.cache_id={session_name}
session.name={session_name}
session.save_path="{dir}/sessions"
{mail}
"#
    );
    crate::write_atomic(&work.join("php.ini"), ini.as_bytes())
}

pub(crate) fn extension_ini(extension_dir: &Path) -> String {
    crate::extensions::DEFAULTS
        .iter()
        // PHP 5.6–7.1 require the full DLL filename. The GD extension
        // shipped as php_gd2.dll until the switch to PHP 8.
        .filter_map(|name| {
            let dll = format!("php_{name}.dll");
            if extension_dir.join(&dll).is_file() {
                Some(format!("extension={dll}\n"))
            } else if *name == "gd" && extension_dir.join("php_gd2.dll").is_file() {
                Some("extension=php_gd2.dll\n".to_owned())
            } else {
                None
            }
        })
        .collect()
}

pub(super) fn prepare_command(cmd: &mut Command, php: &Path, work: &Path) -> Result<(), String> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(PathBuf::from(path(php)?)).chain(std::env::split_paths(&inherited));
    cmd.env(
        "PATH",
        std::env::join_paths(paths).map_err(|e| e.to_string())?,
    )
    .env("PHPRC", path(work)?)
    .env("PHP_INI_SCAN_DIR", "")
    .creation_flags(CREATE_NO_WINDOW);
    Ok(())
}

pub(crate) fn job() -> Result<OwnedHandle, String> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: No name or security descriptor, this creates a private non-inheritable job.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(io_error(std::io::Error::last_os_error()));
    }
    // SAFETY: This freshly allocated handle is now owned exclusively by job.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: limits matches the class and remains valid for the call.
    if unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(io_error(std::io::Error::last_os_error()));
    }
    Ok(job)
}

pub(super) struct Process {
    child: Child,
    job: Option<OwnedHandle>,
}

impl Process {
    pub(super) fn spawn(cmd: &mut Command) -> Result<Self, String> {
        let job = job()?;
        let mut child = cmd.spawn().map_err(io_error)?;
        // SAFETY: Both handles stay open. Only our child enters this job.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let e = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Unable to supervise Apache. {e}"));
        }
        Ok(Self {
            child,
            job: Some(job),
        })
    }

    pub(super) fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(super) fn stop(&mut self) -> Result<(), String> {
        if self.job.is_none() {
            return Ok(());
        }
        if self.is_running() {
            // The WinNT MPM creates this event for each console instance.
            // See httpd 2.4 server/mpm/winnt/mpm_winnt.c, setup_signal_names.
            let name: Vec<_> = format!("ap{}_shutdown\0", self.child.id())
                .encode_utf16()
                .collect();
            // SAFETY: name is terminated and the child handle keeps its PID valid.
            let signal = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
            if !signal.is_null() {
                // SAFETY: OpenEventW returned a valid owned event, released at block end.
                let signal = unsafe { OwnedHandle::from_raw_handle(signal) };
                if unsafe { SetEvent(signal.as_raw_handle()) } != 0 {
                    let start = Instant::now();
                    while self.is_running() && start.elapsed() < Duration::from_secs(6) {
                        thread::sleep(Duration::from_millis(40));
                    }
                }
            }
        }
        // This also closes any worker left behind by a failed parent.
        self.job.take();
        self.child.wait().map_err(io_error)?;
        Ok(())
    }
}
