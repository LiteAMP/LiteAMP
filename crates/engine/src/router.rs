//! Loopback-only port sharing for named sites. Apache still handles HTTP,
//! certificates, TLS and PHP. We only inspect Host or the TLS ClientHello and
//! pass the original bytes through. No listener survives its last site.
use crate::config::valid_domain;
use std::{
    collections::HashMap,
    io,
    net::{Ipv4Addr, TcpListener},
    sync::{Arc, Mutex, Weak},
    thread,
    time::Duration,
};
use tokio::{
    io::{copy_bidirectional, AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{oneshot, Semaphore},
    time::timeout,
};

/// Authorize names before using them in Apache, certificate SANs or the router.
/// An asterisk is never user input. Only the selected primary name can expand.
pub(crate) fn validate_hosts(host: &str, aliases: &[String], wildcard: bool) -> Result<(), String> {
    if host == "127.0.0.1" && aliases.is_empty() && !wildcard {
        return Ok(());
    }
    if !valid_domain(host) {
        return Err("Choose a local hostname such as shop.localhost or shop.test, without a protocol or port.".into());
    }
    if wildcard && (!host.ends_with(".localhost") || host.len() > 251) {
        return Err(
            "Wildcard subdomains require a .localhost domain of at most 251 characters.".into(),
        );
    }
    if aliases.len() > 8 {
        return Err("Use up to 8 aliases per project.".into());
    }
    for (index, name) in aliases.iter().enumerate() {
        if !name.ends_with(".localhost") || !valid_domain(name) {
            return Err(
                "Enter a .localhost alias without a protocol, wildcard, port or path.".into(),
            );
        }
        if name == host || aliases[..index].contains(name) {
            return Err(format!("{name} is already listed for this project."));
        }
        if wildcard && child_of(name, host) {
            return Err(format!("{name} is already covered by *.{host}."));
        }
    }
    Ok(())
}

fn child_of(name: &str, host: &str) -> bool {
    name.split_once('.')
        .is_some_and(|(_, parent)| parent == host)
}

struct Destination {
    backend: u16,
    wildcard: bool,
}

#[derive(Default)]
struct Table(HashMap<String, Destination>);

impl Table {
    fn resolve(&self, name: &str) -> Option<u16> {
        // One exact lookup and at most one parent lookup. Never match more
        // labels than the certificate wildcard, even on plain HTTP.
        if let Some(destination) = self.0.get(name) {
            return Some(destination.backend);
        }
        let (_, parent) = name.split_once('.')?;
        let destination = self.0.get(parent)?;
        (destination.wildcard && valid_domain(name)).then_some(destination.backend)
    }
}

type Routes = Arc<Mutex<Table>>;

#[derive(Default)]
pub(crate) struct Router {
    listeners: HashMap<u16, Weak<Listener>>,
}

struct Listener {
    routes: Routes,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

pub(crate) struct Route {
    listener: Arc<Listener>,
    names: Vec<String>,
}

impl Router {
    pub(crate) fn shared(port: u16, host: &str) -> bool {
        matches!(port, 80 | 443) && valid_domain(host)
    }

    pub(crate) fn available(&self, port: u16, host: &str) -> bool {
        self.available_with(port, host, &mut crate::config::PortProbe::default())
    }

    pub(crate) fn available_with(
        &self,
        port: u16,
        host: &str,
        ports: &mut crate::config::PortProbe,
    ) -> bool {
        if let Some(listener) = self.listeners.get(&port).and_then(Weak::upgrade) {
            return Self::shared(port, host)
                && listener
                    .routes
                    .lock()
                    .is_ok_and(|r| r.resolve(host).is_none());
        }
        ports.free(port)
    }

    pub(crate) fn attach(
        &mut self,
        port: u16,
        host: &str,
        aliases: &[String],
        wildcard: bool,
        backend: u16,
    ) -> Result<Route, String> {
        if !Self::shared(port, host) || backend < 1024 {
            return Err("Only local domains can share ports 80 and 443.".into());
        }
        let listener = match self.listeners.get(&port).and_then(Weak::upgrade) {
            Some(listener) => listener,
            None => {
                if crate::web::loopback_occupied(port) {
                    return Err(format!("Port {port} is already in use."));
                }
                let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| {
                    format!("Unable to share port {port}. Choose a higher port. {e}")
                })?;
                let listener = Arc::new(
                    Listener::new(socket, port == 443)
                        .map_err(|e| format!("Cannot prepare shared port {port}. {e}"))?,
                );
                self.listeners.insert(port, Arc::downgrade(&listener));
                listener
            }
        };
        listener.register(host, aliases, wildcard, backend)
    }
}

impl Listener {
    fn register(
        self: Arc<Self>,
        host: &str,
        aliases: &[String],
        wildcard: bool,
        backend: u16,
    ) -> Result<Route, String> {
        validate_hosts(host, aliases, wildcard)?;
        let names: Vec<_> = std::iter::once(host.to_owned())
            .chain(aliases.iter().cloned())
            .collect();
        {
            let mut routes = self
                .routes
                .lock()
                .map_err(|_| "Cannot access the site list.")?;
            // Publish the entire site atomically. A conflict in a later alias
            // must not leave a route pointing to a failed site's former port.
            if let Some(name) = names.iter().find(|name| routes.resolve(name).is_some()) {
                return Err(format!("Another site is already using {name}."));
            }
            if wildcard && routes.0.keys().any(|name| child_of(name, host)) {
                return Err(format!("Another site already uses a subdomain of {host}."));
            }
            for name in &names {
                routes.0.insert(
                    name.clone(),
                    Destination {
                        backend,
                        wildcard: wildcard && name == host,
                    },
                );
            }
        }
        Ok(Route {
            listener: self,
            names,
        })
    }

    fn new(socket: TcpListener, tls: bool) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let server = {
            let _enter = runtime.enter();
            tokio::net::TcpListener::from_std(socket)?
        };
        let routes = Routes::default();
        let table = routes.clone();
        let (stop, stopped) = oneshot::channel();
        let thread = thread::Builder::new()
            .name("liteamp-router".into())
            .spawn(move || {
                // A bounded set of async connections shares one sleeping thread per
                // standard port, regardless of how many projects are open.
                runtime.spawn(async move {
                    let limit = Arc::new(Semaphore::new(256));
                    loop {
                        let Ok((socket, _)) = server.accept().await else {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        };
                        let Ok(permit) = limit.clone().try_acquire_owned() else {
                            continue;
                        };
                        let routes = table.clone();
                        tokio::spawn(async move {
                            let _permit = permit;
                            let _ = forward(socket, tls, routes).await;
                        });
                    }
                });
                let _ = runtime.block_on(stopped);
            })?;
        Ok(Self {
            routes,
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        if let Ok(mut routes) = self.listener.routes.lock() {
            for name in &self.names {
                routes.0.remove(name);
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid local site request")
}

async fn target(socket: &mut TcpStream, tls: bool) -> io::Result<(String, Vec<u8>)> {
    let mut data = Vec::with_capacity(2048);
    let mut buf = [0u8; 4096];
    let mut acceptor = rustls::server::Acceptor::default();
    loop {
        let n = socket.read(&mut buf).await?;
        if n == 0 || data.len() + n > 65536 {
            return Err(invalid());
        }
        data.extend_from_slice(&buf[..n]);
        if tls {
            let mut input = &buf[..n];
            while !input.is_empty() {
                if acceptor.read_tls(&mut input)? == 0 {
                    return Err(invalid());
                }
                if let Some(hello) = acceptor.accept().map_err(|_| invalid())? {
                    let host = hello
                        .client_hello()
                        .server_name()
                        .ok_or_else(invalid)?
                        .to_ascii_lowercase();
                    return Ok((host, data));
                }
            }
        } else {
            let mut headers = [httparse::EMPTY_HEADER; 100];
            let mut request = httparse::Request::new(&mut headers);
            if request.parse(&data).map_err(|_| invalid())?.is_partial() {
                continue;
            }
            let mut hosts = request
                .headers
                .iter()
                .filter(|h| h.name.eq_ignore_ascii_case("Host"));
            let value = hosts.next().ok_or_else(invalid)?.value;
            if hosts.next().is_some() {
                return Err(invalid());
            }
            let host = std::str::from_utf8(value).map_err(|_| invalid())?;
            let host = host.strip_suffix(":80").unwrap_or(host);
            return Ok((host.to_ascii_lowercase(), data));
        }
    }
}

async fn forward(mut client: TcpStream, tls: bool, routes: Routes) -> io::Result<()> {
    let (host, data) = timeout(Duration::from_secs(10), target(&mut client, tls)).await??;
    let lookup = || routes.lock().ok()?.resolve(&host);
    let Some(port) = lookup() else {
        if !tls {
            client
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
                )
                .await?;
        }
        return Ok(());
    };
    let mut backend = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    // A site may have stopped and released its port during connect.
    if lookup() != Some(port) {
        return Ok(());
    }
    backend.set_nodelay(true)?;
    client.set_nodelay(true)?;
    backend.write_all(&data).await?;
    copy_bidirectional(&mut client, &mut backend).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn only_explicit_local_aliases_and_scoped_wildcards_are_authorized() {
        let host = "demo.localhost";
        let alias = "store.localhost";
        assert!(validate_hosts(host, &[alias.into()], true).is_ok());
        assert!(validate_hosts("demo.test", &[alias.into()], false).is_ok());
        assert!(validate_hosts("127.0.0.1", &[alias.into()], false).is_err());
        assert!(validate_hosts("demo.test", &[], true).is_err());
        assert!(validate_hosts(host, &[alias.into(), alias.into()], false).is_err());
        for invalid in [
            host,
            "*.localhost",
            "bad*.localhost",
            "demo.test",
            "demo.localhost\nInclude x.localhost",
            "store.demo.localhost",
            "x.example.org",
            ".localhost",
        ] {
            assert!(
                validate_hosts(host, &[invalid.into()], true).is_err(),
                "{invalid}"
            );
        }
        let mut aliases = (0..8)
            .map(|i| format!("name{i}.localhost"))
            .collect::<Vec<_>>();
        assert!(validate_hosts(host, &aliases, false).is_ok());
        aliases.push("one-more.localhost".into());
        assert!(validate_hosts(host, &aliases, false).is_err());
        let long = format!(
            "{}{}.localhost",
            ("a".repeat(63) + ".").repeat(3),
            "a".repeat(50)
        );
        assert_eq!(long.len(), 252);
        assert!(validate_hosts(&long, &[], false).is_ok());
        assert!(validate_hosts(&long, &[], true).is_err());
    }

    #[test]
    fn aliases_and_wildcards_register_and_retire_together() {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let listener = Arc::new(Listener::new(socket, false).unwrap());
        let lookup = |name: &str| listener.routes.lock().unwrap().resolve(name);
        let site = listener
            .clone()
            .register("shop.localhost", &["retail.localhost".into()], true, 8080)
            .unwrap();
        for name in [
            "shop.localhost",
            "retail.localhost",
            "eu-west.shop.localhost",
            "0.shop.localhost",
        ] {
            assert_eq!(lookup(name), Some(8080), "{name}");
        }
        for name in [
            "tenant.retail.localhost",
            "deep.eu.shop.localhost",
            "-a.shop.localhost",
            "a-.shop.localhost",
            "xx_shop.shop.localhost",
            ".shop.localhost",
            "othershop.localhost",
            "shop.localhost.invalid",
        ] {
            assert_eq!(lookup(name), None, "{name}");
        }
        for name in ["retail.localhost", "eu.shop.localhost"] {
            assert!(listener
                .clone()
                .register("new.localhost", &[name.into()], false, 8081)
                .is_err());
            assert_eq!(lookup("new.localhost"), None);
            assert_eq!(lookup(name), Some(8080));
        }
        drop(site);
        assert_eq!(lookup("retail.localhost"), None);
        assert_eq!(lookup("eu.shop.localhost"), None);
        let _other = listener
            .clone()
            .register("eu.shop.localhost", &[], false, 8081)
            .unwrap();
        assert!(listener
            .clone()
            .register("shop.localhost", &[], true, 8080)
            .is_err());
        assert_eq!(lookup("shop.localhost"), None);
        assert_eq!(lookup("eu.shop.localhost"), Some(8081));
    }

    // Exercise the real listener without reserving privileged ports on CI.
    #[test]
    fn routes_an_exact_host_and_releases_the_last_listener() {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = socket.local_addr().unwrap();
        let listener = Arc::new(Listener::new(socket, false).unwrap());
        let backend = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = backend.local_addr().unwrap().port();
        let live = listener
            .clone()
            .register("one.localhost", &[], false, port)
            .unwrap();
        assert!(listener
            .clone()
            .register("one.localhost", &[], false, port)
            .is_err());
        let other = listener
            .register("two.localhost", &[], false, port)
            .unwrap();
        let request = |name: &str| {
            let mut socket = std::net::TcpStream::connect(address).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            write!(socket, "GET / HTTP/1.1\r\nHost: {name}\r\n\r\n").unwrap();
            let mut result = String::new();
            socket.read_to_string(&mut result).unwrap();
            result
        };
        assert!(request("unknown.localhost").starts_with("HTTP/1.1 404"));
        drop(other);
        assert!(request("two.localhost").starts_with("HTTP/1.1 404"));
        let expected = b"GET / HTTP/1.1\r\nHost: ONE.localhost:80\r\n\r\n";
        let server = thread::spawn(move || {
            let mut data = [0; 128];
            let (mut incoming, _) = backend.accept().unwrap();
            incoming.read_exact(&mut data[..expected.len()]).unwrap();
            assert_eq!(&data[..expected.len()], expected);
            incoming.write_all(b"served").unwrap();
        });
        assert_eq!(request("ONE.localhost:80"), "served");
        server.join().unwrap();
        drop(live);
        assert!(TcpListener::bind(address).is_ok());
    }
}
