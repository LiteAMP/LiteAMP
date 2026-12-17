//! Loopback-only port sharing for named sites. Apache still handles HTTP,
//! certificates, TLS and PHP. We only inspect Host or the TLS ClientHello and
//! pass the original bytes through. No listener survives its last site.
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

type Routes = Arc<Mutex<HashMap<String, u16>>>;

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
    host: String,
}

impl Router {
    pub(crate) fn shared(port: u16, host: &str) -> bool {
        matches!(port, 80 | 443) && crate::config::valid_domain(host)
    }

    pub(crate) fn available(&self, port: u16, host: &str) -> bool {
        if let Some(listener) = self.listeners.get(&port).and_then(Weak::upgrade) {
            return Self::shared(port, host)
                && listener.routes.lock().is_ok_and(|r| !r.contains_key(host));
        }
        crate::config::free(port)
    }

    pub(crate) fn attach(&mut self, port: u16, host: &str, backend: u16) -> Result<Route, String> {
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
        listener.register(host, backend)
    }
}

impl Listener {
    fn register(self: Arc<Self>, host: &str, backend: u16) -> Result<Route, String> {
        {
            let mut routes = self
                .routes
                .lock()
                .map_err(|_| "Cannot access the site list.")?;
            if routes.contains_key(host) {
                return Err(format!("Another site is already using {host}."));
            }
            routes.insert(host.to_owned(), backend);
        }
        Ok(Route {
            listener: self,
            host: host.to_owned(),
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
            routes.remove(&self.host);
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
    let lookup = || routes.lock().ok()?.get(&host).copied();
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

    // Exercise the real listener without reserving privileged ports on CI.
    #[test]
    fn routes_an_exact_host_and_releases_the_last_listener() {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = socket.local_addr().unwrap();
        let listener = Arc::new(Listener::new(socket, false).unwrap());
        let backend = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = backend.local_addr().unwrap().port();
        let live = listener.clone().register("one.localhost", port).unwrap();
        assert!(listener.clone().register("one.localhost", port).is_err());
        let other = listener.register("two.localhost", port).unwrap();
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
