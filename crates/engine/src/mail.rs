//! Temporary local SMTP capture. No upstream delivery, disk storage or auth.
//! The webview must treat every field, including HTML, as untrusted input.

use mail_parser::{MessageParser, PartKind};
use serde::Serialize;
use std::{
    collections::VecDeque,
    future::{poll_fn, Future},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    task::Poll,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::oneshot;
use uuid::Uuid;

pub(crate) const MAX_MESSAGE: usize = 5 * 1024 * 1024;
pub(crate) const GREETING: &[u8] = b"220 localhost LiteAMP test inbox\r\n";
const MAX_STORAGE: usize = 20 * 1024 * 1024;
const MAX_MESSAGES: usize = 100;
const MAX_CONNECTIONS: usize = 4;
pub(crate) const MAX_RECIPIENTS: usize = 100;

#[derive(Clone, Serialize)]
pub struct MailSummary {
    pub id: String,
    pub subject: String,
    pub from: String,
    pub to: String,
    pub at: u64,
    pub size: usize,
}

#[derive(Clone, Serialize)]
pub struct MailMessage {
    #[serde(flatten)]
    pub summary: MailSummary,
    pub text: String,
    pub html: String,
    pub attachments: Vec<String>,
}

impl MailMessage {
    fn decode(sender: String, recipients: &[String], data: &[u8]) -> Self {
        let mut summary = MailSummary {
            id: Uuid::new_v4().simple().to_string(),
            subject: "(No subject)".into(),
            from: sender,
            to: recipients.join(", "),
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            size: data.len(),
        };
        let parsed = MessageParser::new()
            .max_depth(12)
            .max_parts(128)
            .max_encoded_nesting(1)
            .max_headers(1024)
            .max_header_size(64 * 1024)
            .max_header_values(4096)
            .parse(data);
        let Some(mail) = parsed else {
            return Self {
                summary,
                text: String::from_utf8_lossy(data).into_owned(),
                html: String::new(),
                attachments: Vec::new(),
            };
        };
        if let Some(subject) = mail.subject().filter(|v| !v.trim().is_empty()) {
            summary.subject = subject.chars().take(512).collect();
        }
        if summary.from.is_empty() {
            if let Some(address) = mail
                .from()
                .and_then(|v| v.first())
                .and_then(|m| m.address())
            {
                summary.from = address.chars().take(320).collect();
            }
        }
        let text = mail.body_text(0).unwrap_or_default().into_owned();
        let html = mail
            .html_body()
            .find(|p| matches!(p.kind(), PartKind::Html))
            .and_then(|p| p.text())
            .unwrap_or_default()
            .into_owned();
        // Retain names only, never decode or open files from the sender.
        let attachments = mail
            .attachments()
            .map(|p| {
                p.attachment_name()
                    .unwrap_or("Unnamed attachment")
                    .chars()
                    .take(256)
                    .collect()
            })
            .collect();
        Self {
            summary,
            text,
            html,
            attachments,
        }
    }

    fn cost(&self) -> usize {
        let s = &self.summary;
        s.size.max(
            s.id.capacity()
                + s.subject.capacity()
                + s.from.capacity()
                + s.to.capacity()
                + self.text.capacity()
                + self.html.capacity()
                + self.attachments.iter().map(String::capacity).sum::<usize>(),
        )
    }
}

/// Pass a clone to the listener. Stopping the listener keeps the inbox readable.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<VecDeque<MailMessage>>>);

impl Inbox {
    fn messages(&self) -> MutexGuard<'_, VecDeque<MailMessage>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> Vec<MailSummary> {
        self.messages().iter().map(|m| m.summary.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.messages().len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages().is_empty()
    }

    pub fn latest_id(&self) -> Option<String> {
        self.status().1
    }

    pub(crate) fn status(&self) -> (usize, Option<String>) {
        let messages = self.messages();
        (
            messages.len(),
            messages.front().map(|m| m.summary.id.clone()),
        )
    }

    pub(crate) fn update_latest(&self, previous: &mut Option<String>) -> bool {
        let messages = self.messages();
        let newest = messages.front().map(|m| &m.summary.id);
        if newest == previous.as_ref() {
            return false;
        }
        *previous = newest.cloned();
        true
    }

    pub fn read(&self, id: &str) -> Result<MailMessage, String> {
        self.messages()
            .iter()
            .find(|m| m.summary.id == id)
            .cloned()
            .ok_or_else(|| "This message is no longer in the inbox.".into())
    }

    pub fn delete(&self, id: Option<&str>) -> Result<(), String> {
        let mut messages = self.messages();
        if let Some(id) = id {
            let index = messages
                .iter()
                .position(|m| m.summary.id == id)
                .ok_or("This message is no longer in the inbox.")?;
            messages.remove(index);
        } else {
            messages.clear();
        }
        Ok(())
    }

    fn capture(&self, message: MailMessage) -> bool {
        let cost = message.cost();
        if cost > MAX_STORAGE {
            return false;
        }
        let mut messages = self.messages();
        let mut used = cost + messages.iter().map(MailMessage::cost).sum::<usize>();
        while messages.len() >= MAX_MESSAGES || used > MAX_STORAGE {
            if let Some(old) = messages.pop_back() {
                used -= old.cost();
            }
        }
        messages.push_front(message);
        true
    }

    pub fn listen(&self, port: u16) -> Result<MailServer, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|e| format!("Cannot listen for test mail on 127.0.0.1:{port}. {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .map_err(|e| format!("Cannot start the mail tester. {e}"))?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?
        };
        let (stop, stopped) = oneshot::channel();
        let inbox = self.clone();
        let worker = thread::Builder::new()
            .name("mail-capture".into())
            .spawn(move || runtime.block_on(inbox.serve(listener, stopped)))
            .map_err(|e| format!("Cannot start the mail tester. {e}"))?;
        Ok(MailServer {
            port,
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    async fn serve(&self, listener: tokio::net::TcpListener, mut stopped: oneshot::Receiver<()>) {
        let stopping = Arc::new(AtomicBool::new(false));
        let mut clients: Vec<JoinHandle<()>> = Vec::new();
        // Sleep until a connection or shutdown. Give shutdown priority even if
        // clients keep connecting while the project is stopping.
        while let Some(connection) = poll_fn(|cx| {
            if Pin::new(&mut stopped).poll(cx).is_ready() {
                Poll::Ready(None)
            } else {
                listener.poll_accept(cx).map(Some)
            }
        })
        .await
        {
            let socket = match connection {
                Ok((socket, _)) => socket,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::ConnectionReset
                    ) =>
                {
                    continue
                }
                Err(_) => break,
            };
            let Ok(mut socket) = socket.into_std() else {
                continue;
            };
            clients.retain(|handle| !handle.is_finished());
            if clients.len() == MAX_CONNECTIONS {
                let _ = socket.write_all(b"421 Too many connections\r\n");
                continue;
            }
            let stop = stopping.clone();
            let inbox = self.clone();
            if let Ok(handle) = thread::Builder::new()
                .name("mail-client".into())
                .spawn(move || {
                    let _ = session(&socket, &inbox, &stop);
                    let _ = socket.shutdown(Shutdown::Both);
                })
            {
                clients.push(handle);
            }
        }
        drop(listener);
        stopping.store(true, Ordering::Release);
        for handle in clients {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

pub struct MailServer {
    port: u16,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl MailServer {
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn is_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|h| !h.is_finished())
    }
}

impl Drop for MailServer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn address(value: &str, prefix: &str) -> Option<String> {
    if !value.get(..prefix.len())?.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let path = value[prefix.len()..].trim_start();
    let addr = match path.strip_prefix('<') {
        Some(rest) => rest.split_once('>')?.0,
        None => path.split_ascii_whitespace().next()?,
    };
    (addr.len() <= 320 && !addr.chars().any(char::is_control)).then(|| addr.to_owned())
}

/// Read through the terminating dot. Close the connection on excess input
/// so the remainder can never be interpreted as new SMTP commands.
fn data(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut message = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        let remaining = MAX_MESSAGE - message.len();
        reader
            .by_ref()
            .take((remaining + 3) as u64)
            .read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line == b".\r\n" || line == b".\n" {
            return Ok(Some(message));
        }
        let bytes = line.strip_prefix(b".").unwrap_or(&line);
        if bytes.len() > remaining {
            return Ok(None);
        }
        message.extend_from_slice(bytes);
    }
}

// On Windows, shutting down a cloned stream can leave reads blocked until
// their timeout. Park only while waiting for bytes so Stop can wake us.
struct ClientReader<'a> {
    socket: &'a TcpStream,
    stopping: &'a AtomicBool,
}

impl Read for ClientReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut wait_ms = 1;
        while !self.stopping.load(Ordering::Acquire) {
            match self.socket.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    thread::park_timeout(Duration::from_millis(wait_ms));
                    wait_ms = (wait_ms * 2).min(100);
                }
                other => return other,
            }
        }
        Ok(0)
    }
}

fn session(mut socket: &TcpStream, inbox: &Inbox, stopping: &AtomicBool) -> io::Result<()> {
    socket.set_nodelay(true)?;
    let mut reader = BufReader::new(ClientReader { socket, stopping });
    let mut greeted = false;
    let mut sender = None;
    let mut recipients = Vec::new();
    socket.write_all(GREETING)?;
    for _ in 0..512 {
        let mut line = String::new();
        if reader.by_ref().take(4097).read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.len() > 4096 {
            return socket.write_all(b"500 Command too long\r\n");
        }
        let line = line.trim_end();
        let (command, args) = line.split_once(' ').unwrap_or((line, ""));
        let args = args.trim();
        let response = match command.to_ascii_uppercase().as_str() {
            "QUIT" => return socket.write_all(b"221 Bye\r\n"),
            "NOOP" => "250 OK",
            "EHLO" | "HELO" if args.is_empty() => "501 Host name required",
            "EHLO" | "HELO" | "RSET" => {
                sender = None;
                recipients.clear();
                if !command.eq_ignore_ascii_case("RSET") {
                    greeted = true;
                }
                if command.eq_ignore_ascii_case("EHLO") {
                    write!(socket,"250-localhost\r\n250-8BITMIME\r\n250-SMTPUTF8\r\n250 SIZE {MAX_MESSAGE}\r\n")?;
                    continue;
                }
                "250 OK"
            }
            "MAIL" if !greeted => "503 Send EHLO or HELO first",
            "MAIL" if sender.is_some() => "503 Sender already specified",
            "MAIL" => {
                if args.split_ascii_whitespace().any(|param| {
                    param.split_once('=').is_some_and(|(name, value)| {
                        name.eq_ignore_ascii_case("SIZE")
                            && value.parse::<u64>().is_ok_and(|n| n > MAX_MESSAGE as u64)
                    })
                }) {
                    "552 Message exceeds size limit"
                } else if let Some(addr) = address(args, "FROM:") {
                    sender = Some(addr);
                    "250 Sender accepted"
                } else {
                    "501 Expected MAIL FROM"
                }
            }
            "RCPT" | "DATA" if sender.is_none() => "503 Send MAIL FROM first",
            "RCPT" if recipients.len() == MAX_RECIPIENTS => "452 Too many recipients",
            "RCPT" => {
                if let Some(addr) = address(args, "TO:").filter(|a| !a.is_empty()) {
                    recipients.push(addr);
                    "250 Recipient accepted"
                } else {
                    "501 Expected RCPT TO"
                }
            }
            "DATA" if recipients.is_empty() => "503 Send RCPT TO first",
            "DATA" => {
                socket.write_all(b"354 End with <CRLF>.<CRLF>\r\n")?;
                let Some(bytes) = data(&mut reader)? else {
                    return socket.write_all(b"552 Message exceeds size limit\r\n");
                };
                let message = MailMessage::decode(sender.take().unwrap(), &recipients, &bytes);
                recipients.clear();
                if inbox.capture(message) {
                    "250 Captured locally"
                } else {
                    "552 Message exceeds storage limit"
                }
            }
            _ => "502 Command not supported",
        };
        write!(socket, "{response}\r\n")?;
    }
    socket.write_all(b"421 Session command limit reached\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect(server: &MailServer) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        stream
    }

    #[test]
    fn captures_multiple_messages_and_deletes_only_from_this_inbox() {
        let inbox = Inbox::default();
        let server = inbox.listen(0).unwrap();
        assert!(server.is_running());
        let mut client = connect(&server);
        client
            .write_all(
                concat!(
            "EHLO localhost\r\n",
            "MAIL FROM:<sender@example.invalid> SIZE=75\r\n",
            "RCPT TO:<one@example.invalid>\r\nRCPT TO:<two@example.invalid>\r\n",
            "DATA\r\nSubject: First\r\n\r\n..test\r\n.\r\n",
            "mail from:<>\r\nrcpt to:<two@example.invalid>\r\n",
            "DATA\r\nFrom: Demo <bounce@example.invalid>\r\nSubject: Second\r\n\r\nHello\r\n.\r\n",
            "QUIT\r\n"
        )
                .as_bytes(),
            )
            .unwrap();
        let mut replies = String::new();
        client.read_to_string(&mut replies).unwrap();
        assert!(replies.starts_with("220 "));
        assert!(replies.contains("250 SIZE 5242880"));
        assert_eq!(replies.matches("250 Captured locally").count(), 2);
        assert!(replies.ends_with("221 Bye\r\n"));
        drop(server);
        let mails = inbox.list();
        assert_eq!(mails.len(), 2);
        assert_eq!(mails[0].subject, "Second");
        assert_eq!(mails[0].from, "bounce@example.invalid");
        assert_eq!(mails[1].to, "one@example.invalid, two@example.invalid");
        let first = inbox.read(&mails[1].id).unwrap();
        assert_eq!(first.text, ".test\r\n");
        assert!(first.html.is_empty());
        assert_eq!(serde_json::to_value(&first).unwrap()["subject"], "First");
        assert!(Inbox::default().read(&mails[0].id).is_err());
        inbox.delete(Some(&mails[0].id)).unwrap();
        assert!(inbox.read(&mails[0].id).is_err());
        assert_eq!(inbox.latest_id().as_ref(), Some(&mails[1].id));
        inbox.delete(None).unwrap();
        assert!(inbox.is_empty());
    }

    #[test]
    fn displays_multipart_mime_and_attachment_names() {
        let mail = MailMessage::decode(
            String::new(),
            &[],
            concat!(
                "Subject: =?UTF-8?Q?H=C3=A9llo?=\r\n",
                "MIME-Version: 1.0\r\n",
                "Content-Type: multipart/mixed; boundary=abc\r\n\r\n",
                "--abc\r\nContent-Type: multipart/alternative; boundary=alt\r\n\r\n",
                "--alt\r\nContent-Type: text/plain; charset=utf-8\r\n",
                "Content-Transfer-Encoding: quoted-printable\r\n\r\nHello=20world\r\n",
                "--alt\r\nContent-Type: text/html\r\n\r\n<b>Hello</b>\r\n--alt--\r\n",
                "--abc\r\nContent-Type: application/octet-stream\r\n",
                "Content-Disposition: attachment; filename=\"report.pdf\"\r\n",
                "Content-Transfer-Encoding: base64\r\n\r\nUERG\r\n--abc--\r\n"
            )
            .as_bytes(),
        );
        assert_eq!(mail.summary.subject, "Héllo");
        assert_eq!(mail.text.trim(), "Hello world");
        assert_eq!(mail.html.trim(), "<b>Hello</b>");
        assert_eq!(mail.attachments, ["report.pdf"]);
    }

    #[test]
    fn protocol_errors_and_oversized_messages_do_not_reach_the_inbox() {
        let inbox = Inbox::default();
        let server = inbox.listen(0).unwrap();
        let mut client = connect(&server);
        client
            .write_all(
                concat!(
                    "MAIL FROM:<>\r\n",
                    "HELO local\r\nAUTH LOGIN\r\nSTARTTLS\r\n",
                    "MAIL FROM:<> SIZE=9999999\r\n",
                    "MAIL FROM:<>\r\nDATA\r\nRCPT TO:<me@example.invalid>\r\nRSET\r\n",
                    "DATA\r\nQUIT\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        let mut replies = String::new();
        client.read_to_string(&mut replies).unwrap();
        assert_eq!(
            replies.lines().map(|s| &s[..3]).collect::<Vec<_>>(),
            ["220", "503", "250", "502", "502", "552", "250", "503", "250", "250", "503", "221"]
        );
        assert!(inbox.is_empty());
        let over = vec![b'x'; MAX_MESSAGE + 1];
        assert!(data(&mut over.as_slice()).unwrap().is_none());
        assert!(data(&mut &b"Truncated\r\n"[..]).is_err());
    }

    #[test]
    fn idle_listener_stops_without_a_client_and_can_rebind() {
        let inbox = Inbox::default();
        let server = inbox.listen(0).unwrap();
        let port = server.port();
        let (done, finished) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            drop(server);
            done.send(()).unwrap();
        });
        finished.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        let restarted = inbox.listen(port).unwrap();
        let mut greeting = [0; GREETING.len()];
        connect(&restarted).read_exact(&mut greeting).unwrap();
        assert_eq!(greeting, GREETING);
    }

    #[test]
    fn stopping_closes_partial_connections_and_releases_port() {
        let inbox = Inbox::default();
        let server = inbox.listen(0).unwrap();
        let mut clients = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            let mut client = connect(&server);
            let mut greeting = [0u8; GREETING.len()];
            client.read_exact(&mut greeting).unwrap();
            assert_eq!(greeting, GREETING);
            client.write_all(b"HELO unfinished").unwrap();
            clients.push(client);
        }
        let mut reply = String::new();
        connect(&server).read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "421 Too many connections\r\n");
        let port = server.port();
        assert!(Inbox::default().listen(port).is_err());
        let start = Instant::now();
        drop(server);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(inbox.listen(port).is_ok());
        assert!(inbox.is_empty());
    }

    #[test]
    fn evicts_oldest_messages_at_count_and_storage_limits() {
        let inbox = Inbox::default();
        let mut latest = None;
        assert!(!inbox.update_latest(&mut latest));
        for i in 0..=MAX_MESSAGES {
            inbox.capture(MailMessage::decode(
                i.to_string(),
                &[],
                b"Subject: Hi\r\n\r\nBody",
            ));
            assert!(inbox.update_latest(&mut latest));
            assert!(!inbox.update_latest(&mut latest));
            assert_eq!(inbox.status(), ((i + 1).min(MAX_MESSAGES), latest.clone()));
        }
        assert_eq!(inbox.len(), MAX_MESSAGES);
        assert_eq!(inbox.list().last().unwrap().from, "1");
        for i in 0..MAX_STORAGE / MAX_MESSAGE {
            let mut message = MailMessage::decode(i.to_string(), &[], b"Subject: Large\r\n\r\n");
            message.summary.size = MAX_MESSAGE;
            inbox.capture(message);
        }
        assert_eq!(inbox.len(), MAX_STORAGE / MAX_MESSAGE);
    }
}
