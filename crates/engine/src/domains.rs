//! Only manage one tagged loopback record at a time. The privileged helper
//! takes a verb and a validated .test name, never a path or arbitrary content.
use crate::config::valid_domain;
use std::{
    fs,
    io::{Read, Seek, Write},
    path::PathBuf,
};

fn hosts_path() -> PathBuf {
    #[cfg(windows)]
    {
        // The elevated path must not depend on the parent process environment.
        let mut buf = [0u16; 32768];
        let len = unsafe {
            windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW(
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        } as usize;
        if len == 0 || len >= buf.len() {
            return PathBuf::new();
        }
        PathBuf::from(String::from_utf16_lossy(&buf[..len])).join("System32/drivers/etc/hosts")
    }
    #[cfg(unix)]
    {
        PathBuf::from("/etc/hosts")
    }
}
fn row(host: &str) -> String {
    format!("127.0.0.1 {host} # LiteAMP")
}
fn local(host: &str) -> Result<(), String> {
    if valid_domain(host) && host.ends_with(".test") {
        Ok(())
    } else {
        Err("Only local .test domains can be mapped.".into())
    }
}

#[derive(Default)]
pub(crate) struct Mapping {
    pub owned: bool,
    pub ready: bool,
    conflict: bool,
}
fn inspect(data: &[u8], host: &str) -> Mapping {
    let mut m = Mapping::default();
    let record = row(host);
    for line in String::from_utf8_lossy(data)
        .trim_start_matches('\u{feff}')
        .lines()
    {
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace();
        let Some(ip) = fields.next() else { continue };
        if fields.any(|name| name.trim_end_matches('.').eq_ignore_ascii_case(host)) {
            if line == record {
                m.owned = true
            }
            if ip == "127.0.0.1" {
                m.ready = true
            } else {
                m.conflict = true
            }
        }
    }
    m.ready &= !m.conflict;
    m
}
pub(crate) fn mapping(host: &str) -> Result<Mapping, String> {
    if !host.ends_with(".test") {
        return Ok(Mapping {
            ready: true,
            ..Mapping::default()
        });
    }
    local(host)?;
    let data =
        fs::read(hosts_path()).map_err(|e| format!("Cannot read the system hosts file. {e}"))?;
    Ok(inspect(&data, host))
}

fn edit(data: &[u8], host: &str, add: bool) -> Result<Vec<u8>, String> {
    local(host)?;
    if data.len() > 16 * 1024 * 1024 || data.contains(&0) {
        return Err("Unsupported hosts file encoding or size.".into());
    }
    let m = inspect(data, host);
    let record = row(host);
    if add {
        if m.conflict {
            return Err(
                "This hostname already has another address. Choose a different .test name.".into(),
            );
        }
        let mut out = data.to_vec();
        if !m.ready {
            let eol = if cfg!(windows) || data.windows(2).any(|s| s == b"\r\n") {
                &b"\r\n"[..]
            } else {
                &b"\n"[..]
            };
            if !out.is_empty() && !out.ends_with(b"\n") {
                out.extend_from_slice(eol)
            }
            out.extend_from_slice(record.as_bytes());
            out.extend_from_slice(eol)
        }
        Ok(out)
    } else {
        let mut out = Vec::with_capacity(data.len());
        for line in data.split_inclusive(|b| *b == b'\n') {
            let content = line.strip_suffix(b"\n").unwrap_or(line);
            let content = content.strip_suffix(b"\r").unwrap_or(content);
            if content != record.as_bytes() {
                out.extend_from_slice(line)
            }
        }
        Ok(out)
    }
}

pub fn helper(verb: &str, host: &str) -> Result<(), String> {
    let add = match verb {
        "add" => true,
        "remove" => false,
        _ => return Err("Invalid hosts operation.".into()),
    };
    local(host)?;
    let path = hosts_path();
    let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err("Unsupported hosts file.".into());
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    fs2::FileExt::try_lock_exclusive(&file).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let updated = edit(&bytes, host, add)?;
    if bytes == updated {
        return Ok(());
    }
    let mut replace = |buf: &[u8]| -> std::io::Result<()> {
        file.rewind()?;
        file.write_all(buf)?;
        file.set_len(buf.len() as u64)?;
        file.sync_all()
    };
    if let Err(err) = replace(&updated) {
        replace(&bytes).map_err(|e| format!("Restore failed. {e}"))?;
        return Err(err.to_string());
    }
    Ok(())
}

pub(crate) fn change(host: &str, add: bool) -> Result<(), String> {
    local(host)?;
    let before = mapping(host)?;
    if add && before.conflict {
        return Err("A different address already uses this name. Choose another domain.".into());
    }
    if (add && before.ready) || (!add && !before.owned) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb = if add { "add" } else { "remove" };
    #[cfg(windows)]
    let success = {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
            UI::Shell::*,
        };
        let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let args: Vec<u16> = format!("--liteamp-host {verb} {host}")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: windows_sys::core::w!("runas"),
            lpFile: exe.as_ptr(),
            lpParameters: args.as_ptr(),
            ..Default::default()
        };
        // The helper exits before any desktop window, server config or PHP is loaded.
        unsafe {
            if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
                false
            } else {
                WaitForSingleObject(info.hProcess, INFINITE);
                let mut code = 1;
                let ok = GetExitCodeProcess(info.hProcess, &mut code) != 0 && code == 0;
                CloseHandle(info.hProcess);
                ok
            }
        }
    };
    #[cfg(target_os = "linux")]
    let success = std::process::Command::new("/usr/bin/pkexec")
        .arg(exe)
        .args(["--liteamp-host", verb, host])
        .status()
        .is_ok_and(|s| s.success());
    #[cfg(target_os="macos")]
    let success=std::process::Command::new("/usr/bin/osascript")
        .args(["-e","on run argv","-e",r#"do shell script (quoted form of (item 1 of argv) & " --liteamp-host " & quoted form of (item 2 of argv) & " " & quoted form of (item 3 of argv)) with administrator privileges"#,"-e","end run"])
        .arg(exe).args([verb,host]).status().is_ok_and(|s|s.success());
    let after = mapping(host)?;
    if !success || (add && !after.ready) || (!add && after.owned) {
        return Err("Hosts update cancelled or unavailable. Check permissions, or use an automatic .localhost address.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosts_preserves_manual_entries_and_removes_only_its_own_line() {
        let original = b"# \xff user file\r\n127.0.0.1 other.test   # manual\r\n";
        let host = "my.shop.test";
        let a = edit(original, host, true).unwrap();
        assert!(inspect(&a, host).owned);
        assert_eq!(edit(&a, host, true).unwrap(), a);
        assert_eq!(edit(&a, "other.test", false).unwrap(), a);
        assert_eq!(edit(&a, host, false).unwrap(), original);
        assert!(edit(b"192.0.2.1 bank.test MY.SHOP.TEST\n", host, true).is_err());
        assert_eq!(edit(original, "other.test", true).unwrap(), original);
    }
    #[test]
    fn no_remote_domains_or_host_injection() {
        for host in [
            "",
            "my.localhost",
            "site.com",
            "-foo.test",
            "a.b..test",
            "abc. test",
            "a/b.test",
            "foo\nbar.test",
            "127.0.0.1",
            "a;hostname.test",
            "a*.test",
        ] {
            assert!(edit(b"", host, true).is_err());
        }
    }
}
