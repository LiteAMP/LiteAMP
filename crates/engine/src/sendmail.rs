//! PHP-FPM sendmail_path entry point. Read an RFC 5322 message from stdin.
//! Delivery is restricted to LiteAMP's listener on IPv4 loopback.
use crate::mail::{GREETING, MAX_MESSAGE, MAX_RECIPIENTS};
use mail_parser::MessageParser;
use std::{
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

pub fn send(port: u16) -> Result<(), String> {
    forward(port, io::stdin().lock()).map_err(|e| format!("Unable to capture PHP mail. {e}"))
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn read_reply(reader: &mut impl BufRead, expected: &[u8]) -> io::Result<()> {
    let mut line = Vec::new();
    reader.by_ref().take(512).read_until(b'\n', &mut line)?;
    if !line.starts_with(expected) || !line.ends_with(b"\r\n") {
        return Err(invalid("Expected a reply from the LiteAMP mail tester."));
    }
    Ok(())
}

fn forward(port: u16, input: impl Read) -> io::Result<()> {
    let mut data = Vec::new();
    input
        .take((MAX_MESSAGE + 1) as u64)
        .read_to_end(&mut data)?;
    if data.len() > MAX_MESSAGE {
        return Err(invalid("The message exceeds 5 MiB."));
    }
    let headers = MessageParser::new()
        .max_headers(1024)
        .max_header_size(64 * 1024)
        .max_header_values(4096)
        .parse_headers(&data)
        .ok_or_else(|| invalid("Missing mail headers."))?;
    let sender = headers
        .from()
        .and_then(|v| v.first())
        .and_then(|m| m.address())
        .unwrap_or("php@localhost");
    let recipients = headers
        .all_to()
        .chain(headers.all_cc())
        .chain(headers.all_bcc())
        .flat_map(|v| v.mailboxes())
        .filter_map(|m| m.address())
        .take(MAX_RECIPIENTS + 1)
        .collect::<Vec<_>>();
    if recipients.is_empty() || recipients.len() > MAX_RECIPIENTS {
        return Err(invalid("Provide between 1 and 100 recipients."));
    }
    for address in std::iter::once(sender).chain(recipients.iter().copied()) {
        if address.is_empty()
            || address.len() > 320
            || address.contains(['<', '>'])
            || address.chars().any(char::is_control)
        {
            return Err(invalid("Invalid SMTP address."));
        }
    }

    let timeout = Duration::from_secs(3);
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.set_nodelay(true)?;
    let mut reader = BufReader::new(stream.try_clone()?);
    // Refuse to disclose addresses or content to an unrelated local MTA.
    read_reply(&mut reader, GREETING)?;
    stream.write_all(b"HELO localhost\r\n")?;
    read_reply(&mut reader, b"250 ")?;
    write!(stream, "MAIL FROM:<{sender}>\r\n")?;
    read_reply(&mut reader, b"250 ")?;
    for recipient in recipients {
        write!(stream, "RCPT TO:<{recipient}>\r\n")?;
        read_reply(&mut reader, b"250 ")?;
    }
    stream.write_all(b"DATA\r\n")?;
    read_reply(&mut reader, b"354 ")?;
    let mut out = BufWriter::new(stream);
    for line in data.split_inclusive(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b".") {
            out.write_all(b".")?;
        }
        out.write_all(line)?;
        out.write_all(b"\r\n")?;
    }
    out.write_all(b".\r\n")?;
    out.flush()?;
    read_reply(&mut reader, b"250 ")?;
    // Acknowledged DATA already belongs to the inbox, even if QUIT fails.
    let _ = out.write_all(b"QUIT\r\n").and_then(|_| out.flush());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::Inbox;
    use std::net::TcpListener;

    #[test]
    fn sendmail_preserves_body_and_all_recipients() {
        let inbox = Inbox::default();
        let smtp = inbox.listen(0).unwrap();
        let input = b"From: Demo <sender@example.invalid>\nTo: a@example.invalid, b@example.invalid\nCc: c@example.invalid\nBcc: d@example.invalid\nSubject: Test\n\nHello\n.\n..hello\nend";
        forward(smtp.port(), &input[..]).unwrap();
        let mail = inbox.read(&inbox.latest_id().unwrap()).unwrap();
        assert_eq!(mail.summary.from, "sender@example.invalid");
        assert_eq!(
            mail.summary.to,
            "a@example.invalid, b@example.invalid, c@example.invalid, d@example.invalid"
        );
        assert_eq!(mail.text, "Hello\r\n.\r\n..hello\r\nend\r\n");
    }

    #[test]
    fn never_sends_to_unrelated_local_smtp_server() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            socket.write_all(b"220 localhost other smtp\r\n").unwrap();
            let mut received = Vec::new();
            let _ = socket.read_to_end(&mut received);
            assert!(received.is_empty());
        });
        assert!(forward(port, &b"To: a@example.invalid\n\nSecret text"[..]).is_err());
        worker.join().unwrap();
    }
}
