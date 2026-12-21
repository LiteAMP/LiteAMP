use super::{io_error, DbServer, Engine};
use std::{
    io::{self, Read},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    process::{Child, Command, ExitStatus, Output},
    thread,
    time::{Duration, Instant},
};

// Only short-lived setup utilities can be terminated on a deadline. Keep
// their children in the same private job/group so a timed-out install cannot
// continue writing into a discarded staging directory.
pub(super) fn helper(
    command: &mut Command,
    step: &str,
    timeout: Duration,
) -> Result<ExitStatus, String> {
    let started = Instant::now();
    let mut child = crate::child_group::ChildGroup::spawn(command).map_err(io_error)?;
    loop {
        if child.exited().map_err(io_error)? {
            return child.finish().map_err(io_error);
        }
        if started.elapsed() >= timeout {
            return Err(format!(
                "{step} timed out after {} seconds. Check the runtime, free disk space and folder permissions, then retry.",
                started.elapsed().as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Called during an explicit start, never from the periodically refreshed UI.
/// A previous service can still be releasing its socket at sign-in or restart.
pub(crate) fn wait_for_port(name: &str, port: u16) -> Result<(), String> {
    reserve(name, port, Duration::from_secs(2)).map(drop)
}

pub(super) fn reserve(name: &str, port: u16, grace: Duration) -> Result<TcpListener, String> {
    let deadline = Instant::now() + grace;
    loop {
        // A plain bind on Windows can shadow an existing wildcard listener.
        // Never connect to a foreign service to check whether a port is free.
        let error = if crate::web::loopback_occupied(port) {
            io::ErrorKind::AddrInUse
        } else {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                Ok(listener) => return Ok(listener),
                Err(e) => e.kind(),
            }
        };
        match error {
            io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())));
            }
            io::ErrorKind::AddrInUse => return Err(format!(
                "{name} port {port} is busy. Stop the other service and retry, or edit this project's database port."
            )),
            io::ErrorKind::PermissionDenied => return Err(format!(
                "{name} port {port} is reserved or restricted by the operating system. Check the port reservation or edit this project's database port."
            )),
            _ => return Err(format!("Could not bind {name} to 127.0.0.1:{port}. {error}")),
        }
    }
}

// The startup commands are fixed, small SQL statements with a few bytes of
// output. A connection timeout alone does not cover a stalled response.
pub(super) fn client_output(mut client: Child, timeout: Duration) -> Result<Output, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if client.try_wait().map_err(io_error)?.is_some() {
            return client.wait_with_output().map_err(io_error);
        }
        if Instant::now() >= deadline {
            // Only the short-lived CLI we spawned. Never target a server by PID
            // file or port, and leave server shutdown to the owned DbServer.
            let _ = client.kill();
            let _ = client.wait();
            return Err(
                "The database did not answer its startup query. Allow time for recovery and retry."
                    .into(),
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn mysql_ready(addr: SocketAddr) -> bool {
    // A newly opened TCP socket can accept a connection well before MySQL
    // serves requests. Wait for its protocol 10 greeting before authenticating.
    let timeout = Duration::from_millis(300);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else {
        return false;
    };
    let mut header = [0; 5];
    stream.set_read_timeout(Some(timeout)).is_ok()
        && stream.read_exact(&mut header).is_ok()
        && header[3..] == [0, 10]
}

impl DbServer {
    // Standalone engine callers have no service monitor. The desktop
    // workspace retains its staged children directly in Manager instead.
    pub(super) fn failed_start(mut self, reason: String) -> String {
        if self.stop().is_ok() || !self.is_running() {
            return reason;
        }
        // Windows may not yet have created the shutdown event during recovery.
        // Retain the child handle and database lock until it shuts down, even
        // when the user retries on another port. Never force a recovering server
        // to exit or act on a PID read from disk.
        let worker = thread::Builder::new().spawn(move || {
            while self.is_running() {
                if self.request_stop().is_ok() {
                    let _ = self.child.wait();
                    break;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        if worker.is_ok() {
            format!("{reason} LiteAMP is waiting for the database to shut down safely. Keep the app open and retry later.")
        } else {
            format!("{reason} Could not confirm database shutdown. Check the server before trying again.")
        }
    }

    pub(super) fn await_ready(&mut self, addr: SocketAddr, setup: bool) -> Result<(), String> {
        // Existing clusters can spend considerably longer replaying journals
        // after an unclean shutdown. Healthy starts still finish immediately.
        let budget = if setup { 30 } else { 120 };
        let deadline = Instant::now() + Duration::from_secs(budget);
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().map_err(io_error)? {
                // Another listener may have appeared after releasing our bind.
                reserve("Database", addr.port(), Duration::ZERO)?;
                return Err(format!(
                    "The database process exited during startup ({status}). Check that no other server is using {} and that the drive has free space and write access.",
                    self.data.display()
                ));
            }
            if self.owns_pid(true) && (self.engine == Engine::Postgres || mysql_ready(addr)) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(80));
        }
        Err(format!(
            "The database did not become ready on {addr} within {budget} seconds. Recovery may be taking longer than usual. Check disk space and retry."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn occupied_port_is_left_alone() {
        let owner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = owner.local_addr().unwrap().port();
        let error = reserve("MySQL", port, Duration::ZERO).unwrap_err();
        assert!(error.contains(&format!("MySQL port {port}")));
        owner.set_nonblocking(true).unwrap();
        assert_eq!(
            owner.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn retries_the_original_port_when_a_listener_is_shutting_down() {
        let owner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = owner.local_addr().unwrap().port();
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(150));
                drop(owner);
            });
            wait_for_port("MySQL", port).unwrap();
        });
    }

    #[test]
    fn initialization_timeout_reaps_setup_helper_and_allows_a_retry() {
        const MODE: &str = "LITEAMP_TEST_DATABASE_INIT";
        if let Some(mode) = std::env::var_os(MODE) {
            if mode == "stall" {
                thread::sleep(Duration::from_secs(12));
            }
            return;
        }
        let sandbox = tempfile::tempdir().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "db::startup::tests::initialization_timeout_reaps_setup_helper_and_allows_a_retry",
            ])
            .current_dir(sandbox.path())
            .stdout(std::process::Stdio::null());
        let start = Instant::now();
        let error = helper(
            command.env(MODE, "stall"),
            "Database initialization",
            Duration::from_millis(150),
        )
        .unwrap_err();
        assert!(error.contains("Database initialization timed out"));
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(helper(
            command.env(MODE, "retry"),
            "Database initialization",
            Duration::from_secs(5),
        )
        .unwrap()
        .success());
        sandbox.close().unwrap();
    }

    #[test]
    fn stalled_startup_client_is_bounded() {
        const FLAG: &str = "LITEAMP_TEST_STALLED_DB_CLIENT";
        if std::env::var_os(FLAG).is_some() {
            thread::sleep(Duration::from_secs(5));
            return;
        }
        // Only this test runs in the child. It stands in for a database CLI
        // waiting on a server that accepted the connection and stopped replying.
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "db::startup::tests::stalled_startup_client_is_bounded",
            ])
            .env(FLAG, "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let error = client_output(child, Duration::from_millis(100)).unwrap_err();
        assert!(error.contains("startup query"));
    }

    #[test]
    fn mysql_readiness_requires_a_greeting_and_sends_no_credentials() {
        let owner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = owner.local_addr().unwrap();
        for (header, ready) in [([1, 0, 0, 0, 0xff], false), ([90, 0, 0, 0, 10], true)] {
            thread::scope(|scope| {
                scope.spawn(|| {
                    let (mut client, _) = owner.accept().unwrap();
                    client.write_all(&header).unwrap();
                    assert_eq!(client.read(&mut [0]).unwrap(), 0);
                });
                assert_eq!(mysql_ready(addr), ready);
            });
        }
    }
}
