//! Run Composer without a shell or an interactive console. One shared pipe
//! preserves the order of stdout and stderr, including progress without '\n'.
use std::{
    io::{self, PipeReader, Read},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

struct Running {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    finished: bool,
}

#[cfg(windows)]
impl Running {
    fn spawn(command: &mut Command) -> Result<Self, String> {
        use std::os::windows::{
            io::AsRawHandle,
            process::{ChildExt, CommandExt},
        };
        use windows_sys::Win32::System::{
            JobObjects::AssignProcessToJobObject,
            Threading::{ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED},
        };

        // Assign the job before PHP can start scripts, plugins or Git.
        let job = crate::web::job()?;
        let spawned = command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn();
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = spawned.map_err(launch_error)?;
        // SAFETY: The job, process and suspended primary thread handles stay
        // alive until the call completes. Never resume an unsupervised child.
        if unsafe {
            AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0
                || ResumeThread(child.main_thread_handle().as_raw_handle()) == u32::MAX
        } {
            let err = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(launch_error(err));
        }
        Ok(Self {
            child,
            job: Some(job),
            finished: false,
        })
    }

    fn exited(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }

    fn stop_group(&mut self) {
        // Closing the last job handle also terminates any descendants.
        self.job.take();
    }
}

#[cfg(unix)]
impl Running {
    fn spawn(command: &mut Command) -> Result<Self, String> {
        use std::os::unix::process::CommandExt;
        let child = command.process_group(0).spawn().map_err(launch_error)?;
        Ok(Self {
            child,
            finished: false,
        })
    }

    fn exited(&mut self) -> io::Result<bool> {
        // Keep the group leader unreaped until stop_group, so its process
        // group ID cannot be reused while a script still owns the output pipe.
        // SAFETY: info is zero-initialized for WNOHANG and is writable here.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            if libc::waitid(libc::P_PID, self.child.id(), &mut info, flags) < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    return Ok(false);
                }
                return Err(err);
            }
            Ok(info.si_pid() != 0)
        }
    }

    fn stop_group(&mut self) {
        // SAFETY: A negative ID targets only this private, unreaped group.
        if unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) } != 0 {
            let _ = self.child.kill();
        }
    }
}

impl Running {
    fn finish(&mut self) -> io::Result<i32> {
        self.stop_group();
        let status = self.child.wait()?;
        self.finished = true;
        Ok(status.code().unwrap_or(-1))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}

// Only this worker reads the pipe. Read at most the number of bytes already
// present, so a silent subprocess cannot delay cancellation or hold up quit.
#[cfg(windows)]
fn available(reader: &PipeReader) -> io::Result<usize> {
    use std::{os::windows::io::AsRawHandle, ptr::null_mut};
    use windows_sys::Win32::{Foundation::ERROR_BROKEN_PIPE, System::Pipes::PeekNamedPipe};

    let mut bytes = 0;
    // SAFETY: The borrowed handle remains valid and only bytes is written.
    let ok = unsafe {
        PeekNamedPipe(
            reader.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut bytes,
            null_mut(),
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_BROKEN_PIPE as i32) {
            return Err(err);
        }
    }
    Ok(bytes as usize)
}

#[cfg(unix)]
fn available(reader: &PipeReader) -> io::Result<usize> {
    use std::os::fd::AsRawFd;
    let mut bytes: libc::c_int = 0;
    // SAFETY: The pipe descriptor remains open and FIONREAD writes one int.
    if unsafe { libc::ioctl(reader.as_raw_fd(), libc::FIONREAD, &mut bytes) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes as usize)
}

fn launch_error(err: io::Error) -> String {
    format!("Could not start Composer. {err}")
}

// Keep a trailing partial UTF-8 sequence for the next read. Earlier malformed
// output (for example a legacy console code page) is shown lossily.
fn complete_prefix(bytes: &[u8]) -> usize {
    let start = bytes.iter().rposition(|b| b & 0xc0 != 0x80).unwrap_or(0);
    if std::str::from_utf8(&bytes[start..]).is_err_and(|e| e.error_len().is_none()) {
        start
    } else {
        bytes.len()
    }
}

pub(crate) fn run(
    command: &mut Command,
    cancelled: &AtomicBool,
    output: &mut dyn FnMut(&str),
) -> Result<i32, String> {
    const CANCELLED: &str = "Composer command cancelled.";
    if cancelled.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let (mut reader, writer) = io::pipe().map_err(launch_error)?;
    command
        .stdin(Stdio::null())
        .stdout(writer.try_clone().map_err(launch_error)?)
        .stderr(writer);
    let spawned = Running::spawn(command);
    // The caller owns Command. Release its copies of both write handles now.
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut process = spawned?;
    let io_error = |err| format!("Could not monitor Composer. {err}");
    let mut buf = [0u8; 8192];
    let mut pending = 0;
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        let exited = process.exited().map_err(io_error)?;
        let mut left = available(&reader).map_err(io_error)?;
        if !exited && left == 0 {
            thread::sleep(Duration::from_millis(15));
            continue;
        }
        // Once PHP exits, drain only this final snapshot of the pipe. Never
        // wait for EOF from a descendant that inherited an output handle.
        while left > 0 {
            if cancelled.load(Ordering::Acquire) {
                return Err(CANCELLED.into());
            }
            let n = left.min(buf.len() - pending);
            reader
                .read_exact(&mut buf[pending..pending + n])
                .map_err(io_error)?;
            left -= n;
            let end = pending + n;
            let split = complete_prefix(&buf[..end]);
            if split > 0 {
                output(&String::from_utf8_lossy(&buf[..split]));
            }
            buf.copy_within(split..end, 0);
            pending = end - split;
        }
        if exited {
            if pending > 0 {
                output(&String::from_utf8_lossy(&buf[..pending]));
            }
            return process.finish().map_err(io_error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener, time::Instant};

    fn helper(mode: &str) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "composer_process::tests::fixture", "--nocapture"])
            .env("LITEAMP_COMPOSER_PROCESS_FIXTURE", mode);
        cmd
    }

    // A real process and grandchild, independent of any installed runtimes.
    #[test]
    fn fixture() {
        match std::env::var("LITEAMP_COMPOSER_PROCESS_FIXTURE").as_deref() {
            Ok("flood") => {
                let mut byte = [0u8; 1];
                assert_eq!(io::stdin().read(&mut byte).unwrap(), 0);
                io::stdout()
                    .write_all("€".repeat(45000).as_bytes())
                    .unwrap();
                io::stdout().flush().unwrap();
                io::stderr().write_all(b"END").unwrap();
                std::process::exit(7);
            }
            Ok("parent") => {
                helper("leaf").spawn().unwrap().wait().unwrap();
            }
            Ok("leaf") => {
                let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
                print!("[port={}]", listener.local_addr().unwrap().port());
                io::stdout().flush().unwrap();
                thread::sleep(Duration::from_secs(10));
            }
            _ => {}
        }
    }

    #[test]
    fn merges_streams_and_preserves_utf8_and_exit_status() {
        let mut log = String::new();
        let code = run(&mut helper("flood"), &AtomicBool::new(false), &mut |s| {
            log.push_str(s);
        })
        .unwrap();
        assert_eq!(code, 7);
        assert!(log.ends_with(&format!("{}END", "€".repeat(45000))));
        assert_eq!(complete_prefix(b"ok\xff\xf0\x9f\x98"), 3);
    }

    #[test]
    fn cancellation_prevents_launch_and_stops_script_descendants() {
        let cancelled = AtomicBool::new(true);
        let mut missing = Command::new("absent-composer-process-test");
        assert!(run(&mut missing, &cancelled, &mut |_| {})
            .unwrap_err()
            .contains("cancelled"));
        cancelled.store(false, Ordering::Release);
        assert!(run(&mut missing, &cancelled, &mut |_| {})
            .unwrap_err()
            .contains("start Composer"));
        let mut log = String::new();
        let mut port = None;
        let result = run(&mut helper("parent"), &cancelled, &mut |text| {
            log.push_str(text);
            if let Some((s, _)) = log
                .split_once("[port=")
                .and_then(|(_, s)| s.split_once(']'))
            {
                port = Some(s.parse::<u16>().unwrap());
                cancelled.store(true, Ordering::Release);
            }
        });
        assert!(result.unwrap_err().contains("cancelled"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while TcpListener::bind(("127.0.0.1", port.unwrap())).is_err() {
            assert!(Instant::now() < deadline, "Script survived cancellation");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
