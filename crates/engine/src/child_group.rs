//! Supervise short-lived helpers together with any subprocesses they create.
//! Database servers have their own graceful shutdown and must never use this.
use std::{
    io,
    process::{Child, Command, ExitStatus},
};

pub(crate) struct ChildGroup {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    finished: bool,
}

#[cfg(windows)]
impl ChildGroup {
    pub(crate) fn spawn(command: &mut Command) -> io::Result<Self> {
        use std::os::windows::{
            io::AsRawHandle,
            process::{ChildExt, CommandExt},
        };
        use windows_sys::Win32::System::{
            JobObjects::AssignProcessToJobObject,
            Threading::{ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED},
        };

        // Assign the job before any descendants can start.
        let job = crate::web::job().map_err(io::Error::other)?;
        let spawned = command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn();
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = spawned?;
        // SAFETY: The job, process and suspended primary thread handles stay
        // alive until the call completes. Never resume an unsupervised child.
        if unsafe {
            AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0
                || ResumeThread(child.main_thread_handle().as_raw_handle()) == u32::MAX
        } {
            let err = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        Ok(Self {
            child,
            job: Some(job),
            finished: false,
        })
    }

    pub(crate) fn exited(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }

    fn stop_group(&mut self) {
        // Closing the last job handle also terminates any descendants.
        self.job.take();
    }
}

#[cfg(unix)]
impl ChildGroup {
    pub(crate) fn spawn(command: &mut Command) -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        let child = command.process_group(0).spawn()?;
        Ok(Self {
            child,
            finished: false,
        })
    }

    pub(crate) fn exited(&mut self) -> io::Result<bool> {
        // Keep the group leader unreaped until stop_group, so its process
        // group ID cannot be reused while a descendant is still running.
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

impl ChildGroup {
    pub(crate) fn finish(&mut self) -> io::Result<ExitStatus> {
        self.stop_group();
        let status = self.child.wait()?;
        self.finished = true;
        Ok(status)
    }
}

impl Drop for ChildGroup {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}
