//! The managed web stack. No system configuration or service registration is used.

use crate::extensions::Plan;
use crate::router::{validate_hosts, Route, Router};
use crate::web_options::{ApacheOptions, PhpOptions};
use std::{
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use unix as platform;
#[cfg(windows)]
use windows as platform;
#[cfg(windows)]
pub(crate) use windows::terminal_ini;
#[cfg(windows)]
pub(crate) use windows::{extension_ini, job};
#[cfg(windows)]
pub(crate) use windows::{loopback_listeners, loopback_occupied};
#[cfg(unix)]
pub(crate) fn loopback_occupied(_port: u16) -> bool {
    // A bind to loopback already detects wildcard TCP listeners on Unix.
    false
}

pub struct WebConfig<'a> {
    pub httpd: &'a Path,
    pub php: &'a Path,
    pub fpm: Option<&'a Path>,
    pub root: &'a Path,
    pub work: &'a Path,
    pub port: u16,
    pub host: &'a str,
    pub aliases: &'a [String],
    pub wildcard: bool,
    pub rewrite: crate::RewriteMode,
    pub tls: Option<TlsConfig<'a>>,
    pub smtp_port: Option<u16>,
    pub apache_options: ApacheOptions,
    pub php_options: PhpOptions,
    pub project_id: &'a str,
}

#[derive(Clone, Copy)]
pub struct TlsConfig<'a> {
    pub port: u16,
    pub cert: &'a Path,
    pub key: &'a Path,
}

// Only reserve loopback. Leave a busy port and its owning process untouched.
fn reserve(port: u16, protocol: &str, standard: u16) -> Result<TcpListener, String> {
    if port != standard && port < 1024 {
        return Err(format!(
            "Choose {standard} or a {protocol} port between 1024 and 65535."
        ));
    }
    if loopback_occupied(port) {
        return Err(format!("{protocol} port {port} already has a listener. Choose another port or stop the other service."));
    }
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied && port < 1024 {
            let alternate = if standard == 80 { 8080 } else { 8443 };
            format!("Your system restricts {protocol} port {port}. Try {alternate} and keep LiteAMP running as your regular user.")
        } else {
            format!("Cannot use {protocol} port {port}. Choose another port. {e}")
        }
    })
}

pub struct WebServer {
    pub(crate) php_version: String,
    routes: Vec<Route>,
    httpd: platform::Process,
    #[cfg(unix)]
    php: unix::Pool,
}

impl WebServer {
    pub fn start(config: WebConfig<'_>) -> Result<Self, String> {
        Self::start_inner(config, None, None)
    }

    pub(crate) fn start_managed(
        router: &mut Router,
        plan: Option<&Plan>,
        config: WebConfig<'_>,
    ) -> Result<Self, String> {
        Self::start_inner(config, Some(router), plan)
    }

    fn start_inner(
        config: WebConfig<'_>,
        router: Option<&mut Router>,
        plan: Option<&Plan>,
    ) -> Result<Self, String> {
        config.apache_options.validate()?;
        config.php_options.validate()?;
        let port = config.port;
        validate_hosts(config.host, config.aliases, config.wildcard)?;
        if config.tls.is_some_and(|tls| tls.port == port) {
            return Err("Choose different HTTP and HTTPS ports.".into());
        }
        if config.smtp_port.is_some_and(|smtp| {
            smtp < 1024 || smtp == port || config.tls.is_some_and(|tls| tls.port == smtp)
        }) {
            return Err("Choose a separate SMTP port between 1024 and 65535.".into());
        }
        // Standard ports use the shared Host/SNI listener. Other ports
        // remain direct, with no extra thread or forwarding overhead.
        let reserve_site = |public, protocol, standard| {
            if router.is_some() && public == standard && Router::shared(public, config.host) {
                TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(io_error)
            } else {
                reserve(public, protocol, standard)
            }
        };
        let check = reserve_site(port, "HTTP", 80)?;
        let addr = check.local_addr().map_err(io_error)?;
        let https_check = config
            .tls
            .map(|tls| reserve_site(tls.port, "HTTPS", 443))
            .transpose()?;
        let https_port = https_check
            .as_ref()
            .map(|s| s.local_addr().map(|a| a.port()))
            .transpose()
            .map_err(io_error)?;
        let root = existing(config.root, "Document root")?;
        if !root.is_dir() || root.parent().is_none() {
            return Err("Choose a project folder as the document root.".into());
        }
        let binary = existing(config.httpd, "Apache executable")?;
        let php_cli = existing(config.php, "PHP executable")?;
        let base = binary
            .parent()
            .and_then(Path::parent)
            .ok_or("Invalid Apache path.")?;
        #[cfg(windows)]
        let php_dir = php_cli.parent().ok_or("Invalid PHP path.")?;
        if !php_cli.is_file() || !binary.is_file() {
            return Err("Select the Apache and PHP executable files.".into());
        }

        fs::create_dir_all(config.work).map_err(io_error)?;
        let work = existing(config.work, "Web configuration folder")?;
        if work.starts_with(&root) {
            return Err("Choose a document root outside LiteAMP's private configuration.".into());
        }
        let error_log = work.join("error.log");
        let session_name = session_cookie(config.project_id);
        fs::create_dir_all(work.join("sessions")).map_err(io_error)?;
        let nonce = Uuid::new_v4().simple().to_string();
        let conf = apache_config(base, &root, &work, &nonce, &config, addr.port(), https_port)?;
        // On PHP 8.6, Joomla's session handler can emit warnings before
        // setting cookies. Keep diagnostics in the log so headers still work.
        let log_only = root.join("configuration.php").is_file()
            && root.join("administrator/includes/framework.php").is_file();
        let php_settings = config.php_options.directives(log_only);
        #[cfg(windows)]
        let config_text = windows::configure(
            conf,
            php_dir,
            &work,
            &session_name,
            &config,
            &php_settings,
            plan,
        )?;
        #[cfg(unix)]
        let (config_text, pool) = unix::configure(
            conf,
            &config,
            &work,
            &session_name,
            base,
            plan,
            &php_settings,
        )?;
        let conf_path = work.join("httpd.conf");
        fs::write(&conf_path, config_text).map_err(io_error)?;
        // An unprocessed PHP source file must never satisfy readiness.
        let probe = format!(
            "<?php echo strrev('{}'), '/', PHP_MAJOR_VERSION, '.', PHP_MINOR_VERSION, '.', PHP_RELEASE_VERSION, '/', implode(',',get_loaded_extensions());",
            nonce.chars().rev().collect::<String>()
        );
        fs::write(work.join("health.php"), probe).map_err(io_error)?;
        let mut httpd = command(&binary, &work, &error_log)?;
        httpd.args(["-d", &path(&work)?, "-f", &path(&conf_path)?]);
        #[cfg(windows)]
        windows::prepare_command(&mut httpd, php_dir, &work)?;
        #[cfg(unix)]
        httpd.arg("-DFOREGROUND");
        drop((check, https_check));
        let server = Self {
            php_version: String::new(),
            routes: Vec::new(),
            httpd: platform::Process::spawn(&mut httpd)?,
            #[cfg(unix)]
            php: pool,
        };
        let mut server = server.await_ready(addr, config.host, &nonce, &error_log, plan)?;
        #[cfg(unix)]
        {
            // The CLI and FPM can be separate installations (or changing
            // symlinks). Check the running pool, not just the filenames.
            let cli = command(&php_cli, &work, &error_log)?
                .stdout(Stdio::piped())
                .args([
                    "-n",
                    "-r",
                    "echo PHP_MAJOR_VERSION, '.', PHP_MINOR_VERSION;",
                ])
                .output()
                .map_err(io_error)?;
            let version = String::from_utf8_lossy(&cli.stdout);
            if !cli.status.success()
                || server.php_version.rsplit_once('.').map(|(v, _)| v) != Some(version.trim())
            {
                return Err(format!(
                    "The web server is using PHP {}. Select a matching PHP CLI and PHP-FPM pair.",
                    server.php_version
                ));
            }
        }
        if let Some(router) = router {
            for (public, internal) in [
                Some((port, addr.port())),
                config.tls.map(|tls| tls.port).zip(https_port),
            ]
            .into_iter()
            .flatten()
            {
                if public != internal {
                    server.routes.push(router.attach(
                        public,
                        config.host,
                        config.aliases,
                        config.wildcard,
                        internal,
                    )?);
                }
            }
        }
        Ok(server)
    }

    fn await_ready(
        mut self,
        addr: SocketAddr,
        host: &str,
        nonce: &str,
        log: &Path,
        plan: Option<&Plan>,
    ) -> Result<Self, String> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(12) {
            if !self.is_running() {
                break;
            }
            if let Ok(Some((version, modules))) = probe(addr, host, nonce) {
                if self.is_running() {
                    if let Some(plan) = plan {
                        let loaded = modules
                            .split(',')
                            .map(crate::extensions::normalized)
                            .collect();
                        if let Some(name) = plan.required.difference(&loaded).next() {
                            return Err(format!(
                                "The PHP web server could not load {name}. Check {}.",
                                log.display()
                            ));
                        }
                    }
                    self.php_version = version;
                    return Ok(self);
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.stop();
        Err(format!(
            "Apache and PHP did not pass the startup check. See {}",
            log.display()
        ))
    }

    pub fn is_running(&mut self) -> bool {
        #[cfg(unix)]
        if !self.php.is_running() {
            return false;
        }
        self.httpd.is_running()
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.routes.clear();
        self.httpd.stop()?;
        #[cfg(unix)]
        self.php.stop()?;
        Ok(())
    }
}

impl Drop for WebServer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn probe(addr: SocketAddr, host: &str, nonce: &str) -> std::io::Result<Option<(String, String)>> {
    let timeout = Duration::from_millis(350);
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    write!(
        stream,
        "GET /_liteamp-{nonce}.php HTTP/1.0\r\nHost: {host}\r\nCookie: XDEBUG_IGNORE=1\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = String::new();
    stream.take(8192).read_to_string(&mut response)?;
    Ok(response
        .split_once("\r\n\r\n")
        .filter(|(headers, _)| headers.split_whitespace().nth(1) == Some("200"))
        .and_then(|(_, body)| body.split_once('/'))
        .filter(|(token, _)| *token == nonce)
        .and_then(|(_, data)| data.split_once('/'))
        .filter(|(version, _)| {
            version.split('.').count() == 3 && version.split('.').all(|v| v.parse::<u32>().is_ok())
        })
        .map(|(version, modules)| (version.to_owned(), modules.to_owned())))
}

fn existing(input: &Path, name: &str) -> Result<PathBuf, String> {
    fs::canonicalize(input).map_err(|e| format!("{name} {} is unavailable. {e}", input.display()))
}

fn io_error(e: std::io::Error) -> String {
    format!("Cannot prepare the local web stack. {e}")
}

// Use plain absolute paths for Apache and PHP. Do not allow configuration
// interpolation, control characters or Apache Directory glob patterns.
pub(crate) fn path(input: &Path) -> Result<String, String> {
    let value = input.to_str().ok_or("Use a UTF-8 compatible path.")?;
    #[cfg(windows)]
    let value = value
        .strip_prefix(r"\\?\")
        .unwrap_or(value)
        .replace('\\', "/");
    if value.chars().any(char::is_control)
        || value.contains(['"', '\\', '*', '?', '[', ']'])
        || value.contains("${")
        || value.starts_with("//")
    {
        return Err(
            "Select a local folder without quotes, wildcards or configuration variables.".into(),
        );
    }
    Ok(value.to_string())
}

fn session_cookie(id: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hash);
    format!("LITEAMP{:016X}", hash.finish())
}

fn command(program: &Path, work: &Path, log: &Path) -> Result<Command, String> {
    let stderr = File::options()
        .create(true)
        .append(true)
        .open(log)
        .map_err(io_error)?;
    let mut cmd = Command::new(program);
    crate::extensions::isolated(&mut cmd)
        .current_dir(work)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    Ok(cmd)
}

// Apache's * in ServerAlias can span several labels. Restrict the Host header
// on every request, including keep-alive requests and direct high ports, to
// the same one-label scope as the router and TLS certificate. Inputs have
// passed validate_hosts, so only dots need to be escaped in the expression.
fn host_options(config: &WebConfig<'_>, port: u16, https: bool) -> String {
    if config.aliases.is_empty() && !config.wildcard {
        return if https {
            String::new()
        } else {
            "ServerAlias 127.0.0.1".into()
        };
    }
    let mut aliases = config.aliases.to_vec();
    let mut names = vec![config.host.replace('.', "[.]")];
    names.extend(config.aliases.iter().map(|alias| alias.replace('.', "[.]")));
    if config.wildcard {
        aliases.push(format!("*.{}", config.host));
        let max = (252 - config.host.len()).min(63);
        names.push(format!("(?!-)[a-z0-9-]{{1,{max}}}(?<!-)[.]{}", names[0]));
    }
    let aliases = aliases.join(" ");
    let names = names.join("|");
    format!(
        r#"ServerAlias {aliases}
  UseCanonicalName Off
  <If "%{{HTTP_HOST}} !~ /^(?:{names})(?::{port})?$/i">
    Require all denied
  </If>"#
    )
}

fn apache_config(
    base: &Path,
    root: &Path,
    work: &Path,
    nonce: &str,
    config: &WebConfig<'_>,
    http_bind: u16,
    https_bind: Option<u16>,
) -> Result<String, String> {
    let (port, host, tls) = (config.port, config.host, config.tls);
    let modules = platform::module_dir(base);
    let (extra_modules, directory_rules) = crate::rewrites::directives(config, root, &modules)?;
    let http_hosts = host_options(config, port, false);
    let cache = tls.is_some() && modules.join("mod_socache_shmcb.so").is_file();
    let mut directives = String::new();
    for name in ["authz_core", "alias", "mime", "dir"]
        .into_iter()
        .chain(platform::EXTRA_MODULES.iter().copied())
        .chain(cache.then_some("socache_shmcb"))
        .chain(tls.map(|_| "ssl"))
    {
        let module = path(&modules.join(format!("mod_{name}.so")))?;
        directives.push_str(&format!(
            "<IfModule !{name}_module>\nLoadModule {name}_module \"{module}\"\n</IfModule>\n"
        ));
    }

    if cache {
        let file = path(&work.join("ssl_scache"))?;
        directives.push_str(&format!("SSLSessionCache \"shmcb:{file}(128000)\"\n"));
    }
    let https = match tls {
        Some(tls) => {
            let cert = existing(tls.cert, "HTTPS certificate")?;
            let key = existing(tls.key, "HTTPS private key")?;
            if !cert.is_file() || !key.is_file() || cert.starts_with(root) || key.starts_with(root)
            {
                return Err(
                    "Keep the HTTPS certificate and private key outside the document root.".into(),
                );
            }
            let cert = path(&cert)?;
            let key = path(&key)?;
            let port = tls.port;
            let bind = https_bind.unwrap_or(port);
            let https_hosts = host_options(config, port, true);
            format!(
                r#"
Listen 127.0.0.1:{bind} https
<VirtualHost 127.0.0.1:{bind}>
  ServerName https://{host}:{port}
  {https_hosts}
  SSLEngine on
  SSLProtocol -all +TLSv1.2 +TLSv1.3
  SSLCertificateFile "{cert}"
  SSLCertificateKeyFile "{key}"
</VirtualHost>
"#
            )
        }
        None => String::new(),
    };
    let types = [
        base.join("conf/mime.types"),
        PathBuf::from("/etc/mime.types"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .unwrap_or_else(|| work.join("mime.types"));
    if !types.is_file() {
        fs::write(&types, "text/html html htm\ntext/css css\ntext/javascript js mjs\ntext/plain txt\napplication/json json\nimage/png png\nimage/jpeg jpg jpeg\nimage/svg+xml svg\nimage/webp webp\nfont/woff2 woff2\n").map_err(io_error)?;
    }
    let types = path(&types)?;
    let root = path(root)?;
    let work = path(work)?;
    let apache_settings = config.apache_options.directives();
    // Apache otherwise caps requests at 1 GiB even for larger PHP POST limits.
    let body_limit = u64::from(config.php_options.post_mb) * 1024 * 1024;
    Ok(format!(
        r#"
ServerRoot "{work}"
{directives}
{extra_modules}
DefaultRuntimeDir "{work}"
PidFile "{work}/httpd.pid"
ErrorLog "{work}/error.log"
{apache_settings}
LimitRequestBody {body_limit}
TypesConfig "{types}"
ServerTokens Prod
ServerSignature Off
TraceEnable Off
ServerName {host}:{port}
Listen 127.0.0.1:{http_bind} http
StrictHostCheck On
UseCanonicalName On
<VirtualHost 127.0.0.1:{http_bind}>
  ServerName {host}:{port}
  {http_hosts}
</VirtualHost>
{https}

<Directory />
  AllowOverride None
  Options None
  Require all denied
</Directory>
DocumentRoot "{root}"
<Directory "{root}">
  Require all granted
  DirectoryIndex index.php index.html
  {directory_rules}
</Directory>
Alias "/_liteamp-{nonce}.php" "{work}/health.php"
<Directory "{work}">
  <Files "health.php">
    Require all granted
  </Files>
</Directory>
<FilesMatch "(?i)^(?:\.|composer\.(json|lock)$|wp-config\.php$|configuration\.php$|.*\.(?:ini|log|sql|bak)$)">
  Require all denied
</FilesMatch>
<LocationMatch "(?:^|/)\.">
  Require all denied
</LocationMatch>
"#
    ))
}

#[cfg(test)]
pub(crate) fn https_request(host: &str, secure: u16, ca: &Path) -> std::process::Output {
    #[cfg(windows)]
    let curl = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/curl.exe");
    #[cfg(unix)]
    let curl = Path::new("/usr/bin/curl");
    Command::new(curl)
        .args([
            "--disable",
            // An ephemeral CA doesn't publish a revocation list. Keep
            // Schannel's chain and hostname verification enabled.
            #[cfg(windows)]
            "--ssl-revoke-best-effort",
            "--noproxy",
            "*",
            "--fail",
            "--show-error",
            "--silent",
            "--max-time",
            "6",
            "--cacert",
        ])
        .arg(ca)
        .arg("--resolve")
        .arg(format!("{host}:{secure}:127.0.0.1"))
        .arg(format!("https://{host}:{secure}/"))
        .output()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prevents_directive_and_glob_injection() {
        for s in ["bad\nInclude *.conf", "abc\"x", "${PATH}", "dir[0]", "?"] {
            assert!(path(Path::new(s)).is_err());
        }
        assert!(path(Path::new("my café")).is_ok());
        assert_ne!(session_cookie("one"), session_cookie("two"));
        for host in [
            "",
            "localhost:443",
            "a..b",
            "-abc.test",
            "x*test",
            "a\nInclude",
            "a\tb",
            "*.example",
            "x/y",
            "x${site}",
        ] {
            assert!(validate_hosts(host, &[], false).is_err());
        }
        for host in ["example.test", "hello.localhost", "127.0.0.1"] {
            assert!(validate_hosts(host, &[], false).is_ok());
        }
    }

    #[test]
    fn separates_standard_ports_and_protects_private_keys() {
        assert!(reserve(0, "HTTP", 80).is_err());
        assert!(reserve(443, "HTTP", 80).is_err());
        assert!(reserve(80, "HTTPS", 443).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("www");
        fs::create_dir(&root).unwrap();
        let key = root.join("server.key");
        let cert = tmp.path().join("server.crt");
        fs::write(&key, "private").unwrap();
        fs::write(&cert, "public").unwrap();
        let root = fs::canonicalize(root).unwrap();
        fs::write(root.join("index.php"), "<?php").unwrap();
        let config = |key: &Path| {
            apache_config(
                tmp.path(),
                &root,
                tmp.path(),
                "123",
                &WebConfig {
                    httpd: tmp.path(),
                    php: tmp.path(),
                    fpm: None,
                    root: &root,
                    work: tmp.path(),
                    port: 80,
                    host: "example.localhost",
                    aliases: &[],
                    wildcard: false,
                    rewrite: Default::default(),
                    tls: Some(TlsConfig {
                        port: 443,
                        key,
                        cert: &cert,
                    }),
                    smtp_port: None,
                    apache_options: ApacheOptions::default(),
                    php_options: PhpOptions::default(),
                    project_id: "test",
                },
                80,
                Some(443),
            )
        };
        assert!(config(&key).is_err());
        let outside = tmp.path().join("server.key");
        fs::rename(key, &outside).unwrap();
        let conf = config(&outside).unwrap();
        assert!(conf.contains("Listen 127.0.0.1:80 http\n"));
        assert!(conf.contains("Listen 127.0.0.1:443 https\n"));
        assert_eq!(conf.matches("Listen ").count(), 2);
        assert!(conf.contains("ServerName https://example.localhost:443"));
        assert!(conf.contains("StrictHostCheck On"));
        assert!(conf.contains("SSLEngine on"));
        assert!(conf.contains("FallbackResource /index.php"));
        assert!(conf.contains("Timeout 60\nKeepAlive On\nKeepAliveTimeout 5\nMaxKeepAliveRequests 100\nLogLevel warn\n"));
    }

    #[test]
    #[cfg(windows)]
    fn detects_loopback_listener_without_connecting() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(loopback_occupied(port));
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        drop(listener);
        assert!(!loopback_occupied(port));
    }
    #[test]
    fn leaves_occupied_port_alone() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let absent = Path::new("absent");
        let result = WebServer::start(WebConfig {
            httpd: absent,
            php: absent,
            fpm: None,
            root: absent,
            work: absent,
            port,
            host: "127.0.0.1",
            aliases: &[],
            wildcard: false,
            rewrite: Default::default(),
            tls: None,
            smtp_port: None,
            apache_options: ApacheOptions::default(),
            php_options: PhpOptions::default(),
            project_id: "test",
        });
        assert!(result.err().unwrap().contains(&port.to_string()));
        TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    }

    fn request(port: u16, name: &str, route: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET {route} HTTP/1.0\r\nHost: {name}:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    #[ignore = "requires LITEAMP_HTTPD, LITEAMP_PHP and on Unix LITEAMP_FPM"]
    fn real_http_stack() {
        let httpd = PathBuf::from(std::env::var_os("LITEAMP_HTTPD").unwrap());
        let php = PathBuf::from(std::env::var_os("LITEAMP_PHP").unwrap());
        let fpm = std::env::var_os("LITEAMP_FPM").map(PathBuf::from);
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("private config");
        let root = dir.path().join("café project");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("index.php"),"<?php echo 'PHP ' . PHP_MAJOR_VERSION . ' ' . implode(',', PDO::getAvailableDrivers()); echo function_exists('mail') ? ' mail on' : ' mail off';").unwrap();
        fs::write(root.join(".env"), "secret").unwrap();
        fs::write(root.join(".git/config"), "secret").unwrap();
        fs::write(root.join("demo.txt"), "asset").unwrap();
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        for _ in 0..2 {
            let started = Instant::now();
            let mut server = WebServer::start(WebConfig {
                httpd: &httpd,
                php: &php,
                fpm: fpm.as_deref(),
                root: &root,
                work: &work,
                port,
                host: "demo.localhost",
                aliases: &[],
                wildcard: false,
                rewrite: Default::default(),
                tls: None,
                smtp_port: None,
                apache_options: ApacheOptions::default(),
                php_options: PhpOptions::default(),
                project_id: "alpha",
            })
            .unwrap_or_else(|e| {
                panic!(
                    "{e}\n{}",
                    fs::read_to_string(work.join("error.log")).unwrap_or_default()
                )
            });
            eprintln!("Web readiness: {:?}", started.elapsed());
            for route in ["/", "/orders/12"] {
                let text = request(port, "127.0.0.1", route);
                assert!(
                    text.contains("PHP 8")
                        && text.contains("mysql")
                        && text.contains("pgsql")
                        && text.contains("mail off"),
                    "{text}"
                );
            }
            assert!(request(port, "127.0.0.1", "/demo.txt").ends_with("asset"));
            assert!(request(port, "demo.localhost", "/demo.txt").ends_with("asset"));
            for route in ["/.env", "/.git/config"] {
                let text = request(port, "127.0.0.1", route);
                assert!(
                    text.contains("403 Forbidden") && !text.contains("secret"),
                    "{text}"
                );
            }
            let other = request(port, "untrusted.invalid", "/");
            assert!(other.contains("400 Bad Request"), "{other}");
            let stopping = Instant::now();
            server.stop().unwrap();
            eprintln!("Web shutdown: {:?}", stopping.elapsed());
            assert!(!server.is_running());
            assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
        }
    }

    #[test]
    #[ignore = "requires LITEAMP_HTTPD, LITEAMP_PHP and on Unix LITEAMP_FPM"]
    fn real_web_options() {
        let httpd = PathBuf::from(std::env::var_os("LITEAMP_HTTPD").unwrap());
        let php = PathBuf::from(std::env::var_os("LITEAMP_PHP").unwrap());
        let fpm = std::env::var_os("LITEAMP_FPM").map(PathBuf::from);
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("private");
        let root = dir.path().join("site");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("index.php"), r#"<?php
            echo json_encode([
                ini_get('memory_limit'), ini_get('upload_max_filesize'), ini_get('post_max_size'),
                (int)ini_get('max_execution_time'), (int)ini_get('max_input_time'),
                (int)ini_get('max_input_vars'), (int)ini_get('max_file_uploads'),
                (bool)ini_get('log_errors'), (bool)ini_get('display_errors'), error_reporting() === E_ALL,
                function_exists('opcache_get_status') ? (bool)opcache_get_status(false) : null
            ]);
        "#).unwrap();
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        for joomla in [false, true] {
            if joomla {
                fs::create_dir_all(root.join("administrator/includes")).unwrap();
                fs::write(root.join("configuration.php"), "<?php").unwrap();
                fs::write(root.join("administrator/includes/framework.php"), "<?php").unwrap();
            }
            let mut server = WebServer::start(WebConfig {
                httpd: &httpd,
                php: &php,
                fpm: fpm.as_deref(),
                root: &root,
                work: &work,
                port,
                host: "127.0.0.1",
                aliases: &[],
                wildcard: false,
                rewrite: Default::default(),
                tls: None,
                smtp_port: None,
                project_id: "options",
                apache_options: ApacheOptions {
                    timeout_sec: 25,
                    keep_alive: false,
                    keep_alive_timeout_sec: 2,
                    max_keep_alive_requests: 0,
                    log_level: crate::web_options::LogLevel::Info,
                    front_controller: false,
                },
                php_options: PhpOptions {
                    debug: true,
                    memory_mb: 192,
                    upload_mb: 12,
                    post_mb: 4096,
                    max_execution_sec: 91,
                    max_input_sec: 88,
                    max_input_vars: 1501,
                    max_file_uploads: 7,
                    opcache: !joomla,
                },
            })
            .unwrap_or_else(|e| {
                panic!(
                    "{e}\n{}",
                    fs::read_to_string(work.join("error.log")).unwrap_or_default()
                )
            });
            let conf = fs::read_to_string(work.join("httpd.conf")).unwrap();
            assert!(conf.contains("Timeout 25\nKeepAlive Off\nKeepAliveTimeout 2\nMaxKeepAliveRequests 0\nLogLevel info\nLimitRequestBody 4294967296"));
            assert!(request(port, "127.0.0.1", "/missing").contains("404 Not Found"));
            let response = request(port, "127.0.0.1", "/");
            let body = response.split_once("\r\n\r\n").unwrap().1;
            let mut settings: Vec<serde_json::Value> = serde_json::from_str(body).unwrap();
            let cache = settings.pop().unwrap();
            if !cache.is_null() {
                assert_eq!(cache, !joomla);
            }
            assert_eq!(
                serde_json::Value::Array(settings),
                serde_json::json!(["192M", "12M", "4096M", 91, 88, 1501, 7, true, !joomla, true])
            );
            server.stop().unwrap();
        }
    }

    #[test]
    #[ignore = "requires managed PHP and Apache with mod_ssl and curl"]
    fn real_https_stack() {
        let httpd = PathBuf::from(std::env::var_os("LITEAMP_HTTPD").unwrap());
        let php = PathBuf::from(std::env::var_os("LITEAMP_PHP").unwrap());
        let fpm = std::env::var_os("LITEAMP_FPM").map(PathBuf::from);
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("private config");
        let root = dir.path().join("café project");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("index.php"), r#"<?php
            echo ($_SERVER['HTTPS'] ?? 'off') . ' ' . $_SERVER['SERVER_NAME'] . ':' . $_SERVER['SERVER_PORT'];
            if (function_exists('mail')) {
                echo ' mail ' . (PHP_OS_FAMILY === 'Windows' ? ini_get('SMTP') . ':' . ini_get('smtp_port') : ini_get('sendmail_path'));
            }
        "#).unwrap();

        // Trust this temporary issuer only for the curl call below.
        let host = "store.localhost";
        let aliases = ["outlet.localhost".into(), "eu.storefront.localhost".into()];
        let (site, ca) =
            crate::tls::test_certificate(host, &aliases, true, &dir.path().join("certs"));

        let (port, secure) = if std::env::var_os("LITEAMP_TEST_STANDARD_PORTS").is_some() {
            (80, 443)
        } else {
            let sockets = [(); 2].map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
            (
                sockets[0].local_addr().unwrap().port(),
                sockets[1].local_addr().unwrap().port(),
            )
        };
        let mut router = Router::default();
        let mut server = WebServer::start_managed(
            &mut router,
            None,
            WebConfig {
                httpd: &httpd,
                php: &php,
                fpm: fpm.as_deref(),
                root: &root,
                work: &work,
                port,
                host,
                aliases: &aliases,
                wildcard: true,
                rewrite: Default::default(),
                tls: Some(TlsConfig {
                    port: secure,
                    cert: &site.cert,
                    key: &site.key,
                }),
                smtp_port: Some(1025),
                apache_options: ApacheOptions::default(),
                php_options: PhpOptions::default(),
                project_id: "https",
            },
        )
        .unwrap_or_else(|e| {
            panic!(
                "{e}\n{}",
                fs::read_to_string(work.join("error.log")).unwrap_or_default()
            )
        });
        for name in [
            host,
            &aliases[0],
            &aliases[1],
            "tenant-2.store.localhost",
            "a.store.localhost",
        ] {
            let plain = request(port, name, "/");
            assert!(
                plain.contains(&format!("off {name}:{port} mail ")),
                "{plain}"
            );
            let out = https_request(name, secure, &ca);
            assert!(
                out.status.success(),
                "{name}: {}\n{}",
                String::from_utf8_lossy(&out.stderr),
                fs::read_to_string(work.join("error.log")).unwrap_or_default()
            );
            let body = String::from_utf8(out.stdout).unwrap();
            assert!(
                body.starts_with(&format!("on {name}:{secure} mail ")),
                "{body}"
            );
            #[cfg(windows)]
            assert!(body.ends_with("127.0.0.1:1025"), "{body}");
            #[cfg(unix)]
            assert!(body.ends_with(" --liteamp-sendmail 1025"), "{body}");
        }
        for name in [
            "wrong.localhost",
            "deep.tenant.store.localhost",
            "tenant.outlet.localhost",
        ] {
            let plain = request(port, name, "/");
            assert!(
                plain.starts_with("HTTP/1.0 4") || plain.starts_with("HTTP/1.1 4"),
                "{plain}"
            );
            let status = https_request(name, secure, &ca).status.code();
            // Shared ports reject an unknown SNI before the TLS handshake.
            // On high ports curl rejects unlisted names in the certificate.
            assert!(
                status == Some(60) || (secure == 443 && status == Some(35)),
                "{name}: {status:?}"
            );
        }
        server.stop().unwrap();
        for port in [port, secure] {
            assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
        }
    }
}
