//! The desktop app has no console. Inheriting its standard handles can give
//! cmd.exe immediate EOF even with /K and CREATE_NEW_CONSOLE. Let Windows
//! assign all three handles from the new console instead.
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::Command,
    ptr::null,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION,
    STARTF_USESHOWWINDOW, STARTUPINFOW,
};

pub(super) fn command() -> Result<Command, String> {
    let system = env::var_os("SystemRoot").ok_or("Cannot find the system directory.")?;
    Ok(Command::new(
        PathBuf::from(system).join(r"System32\cmd.exe"),
    ))
}

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut data: Vec<_> = value.encode_wide().collect();
    if data.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid terminal path or environment.",
        ));
    }
    data.push(0);
    Ok(data)
}

// Reuse the project CLI's PHP, Composer and PATH overrides, including removals.
// Windows environment names are case-insensitive. Preserve the original values.
fn environment(cmd: &Command) -> io::Result<Vec<u16>> {
    let key = |s: &OsStr| s.to_string_lossy().to_uppercase();
    let mut vars: BTreeMap<_, _> = env::vars_os().map(|(k, v)| (key(&k), (k, v))).collect();
    for (name, value) in cmd.get_envs() {
        if let Some(value) = value {
            vars.insert(key(name), (name.to_owned(), value.to_owned()));
        } else {
            vars.remove(&key(name));
        }
    }
    let mut block = Vec::new();
    for (mut name, value) in vars.into_values() {
        name.push("=");
        name.push(value);
        block.extend(wide(&name)?);
    }
    block.push(0);
    Ok(block)
}

pub(super) fn open(cmd: &Command, root: &Path) -> io::Result<OwnedHandle> {
    spawn(cmd, root, "cmd.exe /D /K")
}

fn spawn(cmd: &Command, root: &Path, line: &'static str) -> io::Result<OwnedHandle> {
    let program = wide(cmd.get_program())?;
    let directory = wide(root.as_os_str())?;
    let mut line = wide(OsStr::new(line))?;
    let block = environment(cmd)?;
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        // Hide the real test console. Production launches an interactive window.
        dwFlags: if cfg!(test) { STARTF_USESHOWWINDOW } else { 0 },
        ..Default::default()
    };
    let mut child = PROCESS_INFORMATION::default();
    // SAFETY: All buffers remain live through CreateProcessW. The command line
    // is writable, the environment is double-NUL terminated, and the child
    // inherits no handles. Each successful handle gets exactly one owner.
    unsafe {
        if CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr().cast(),
            directory.as_ptr(),
            &startup,
            &mut child,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        drop(OwnedHandle::from_raw_handle(child.hThread));
        Ok(OwnedHandle::from_raw_handle(child.hProcess))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::windows::io::AsRawHandle};
    use windows_sys::Win32::{
        Foundation::WAIT_TIMEOUT,
        System::Threading::{TerminateProcess, WaitForSingleObject},
    };

    #[test]
    fn console_stays_open_with_project_directory_and_environment() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Site & CMS (1) %PATH% 日本");
        fs::create_dir(&root).unwrap();
        let mut cmd = command().unwrap();
        cmd.env("PHPRC", "fixture.ini")
            .env("LITEAMP_COMPOSER_PHP", "fixture-php.exe");
        let check = |process: OwnedHandle| {
            // SAFETY: Only the hidden cmd.exe started above is stopped. The
            // process handle stays owned until the wait completes.
            let status = unsafe {
                let handle = process.as_raw_handle();
                let outcome = WaitForSingleObject(handle, 1500);
                TerminateProcess(handle, 0);
                WaitForSingleObject(handle, 5000);
                outcome
            };
            assert_eq!(status, WAIT_TIMEOUT, "cmd exited before receiving input");
        };
        check(open(&cmd, &root).unwrap());
        check(
            spawn(
                &cmd,
                &root,
                r#"cmd.exe /D /K "set PHPRC>php.txt&set LITEAMP_COMPOSER_PHP>composer.txt""#,
            )
            .unwrap(),
        );
        assert_eq!(
            fs::read_to_string(root.join("php.txt")).unwrap().trim(),
            "PHPRC=fixture.ini"
        );
        assert_eq!(
            fs::read_to_string(root.join("composer.txt"))
                .unwrap()
                .trim(),
            "LITEAMP_COMPOSER_PHP=fixture-php.exe"
        );
    }
}
