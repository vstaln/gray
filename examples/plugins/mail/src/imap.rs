use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use crate::store::Account;
use crate::text::line;

const PATIENCE: Duration = Duration::from_secs(12);
const MOST: usize = 60_000_000;

trait Wire: Read + Write {}
impl<T: Read + Write> Wire for T {}

pub struct Mailbox {
    at: BufReader<Box<dyn Wire>>,
    host: String,
    count: u32,
}

pub struct Row {
    pub said: String,
    pub held: Vec<u8>,
}

pub fn quoted(said: &str) -> String {
    format!("\"{}\"", said.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Mailbox {
    pub fn open(about: &Account) -> Result<Self, String> {
        let (name, port) = match about.host.split_once(':') {
            Some((name, port)) => (name, port.parse().ok()),
            None => (about.host.as_str(), None),
        };
        let here = matches!(name, "127.0.0.1" | "localhost");
        let port = port.unwrap_or(if here { 143 } else { 993 });
        let silent = |e: &dyn std::fmt::Display| format!("{} did not answer: {e}", about.host);
        let mut stream = Err("no address".to_string());
        for at in (name, port).to_socket_addrs().map_err(|e| silent(&e))? {
            stream = TcpStream::connect_timeout(&at, PATIENCE).map_err(|e| e.to_string());
            if stream.is_ok() {
                break;
            }
        }
        let stream = stream.map_err(|e| silent(&e))?;
        let _ = stream.set_read_timeout(Some(PATIENCE));
        let _ = stream.set_write_timeout(Some(PATIENCE));
        let wire: Box<dyn Wire> = match here {
            true => Box::new(stream),
            false => {
                let roots = webpki_roots::TLS_SERVER_ROOTS.to_vec();
                let ring = Arc::new(rustls::crypto::ring::default_provider());
                let config = rustls::ClientConfig::builder_with_provider(ring)
                    .with_safe_default_protocol_versions()
                    .map_err(|e| silent(&e))?
                    .with_root_certificates(rustls::RootCertStore { roots })
                    .with_no_client_auth();
                let name = name.to_string().try_into().map_err(|e| silent(&e))?;
                let tls = rustls::ClientConnection::new(Arc::new(config), name);
                Box::new(rustls::StreamOwned::new(
                    tls.map_err(|e| silent(&e))?,
                    stream,
                ))
            }
        };
        let mut mailbox = Self {
            at: BufReader::new(wire),
            host: about.host.clone(),
            count: 0,
        };
        let hello = mailbox.row()?;
        if !hello.said.starts_with("* OK") {
            return Err(format!(
                "{} did not let us in: {}",
                about.host,
                line(&hello.said, 160)
            ));
        }
        let plain = |said: &str| said.is_ascii() && !said.contains(char::is_control);
        if !plain(&about.address) || !plain(&about.password) {
            return Err("the address and the password can only hold plain characters".into());
        }
        let (address, password) = (quoted(&about.address), quoted(&about.password));
        mailbox
            .ask(&format!("LOGIN {address} {password}"), None)
            .map_err(|e| format!("{} refused the sign-in: {e}", about.host))?;
        Ok(mailbox)
    }

    fn row(&mut self) -> Result<Row, String> {
        let silent = |host: &str, e: &dyn std::fmt::Display| format!("{host} did not answer: {e}");
        let (mut said, mut held) = (String::new(), Vec::new());
        loop {
            let mut text = Vec::new();
            let got = self
                .at
                .by_ref()
                .take(1_000_000)
                .read_until(b'\n', &mut text);
            if got.map_err(|e| silent(&self.host, &e))? == 0 {
                return Err(silent(&self.host, &"it hung up"));
            }
            let text = String::from_utf8_lossy(text.trim_ascii_end()).into_owned();
            said.push_str(&text);
            let size = text
                .strip_suffix('}')
                .and_then(|text| text.rsplit_once('{'));
            let Some(size) = size.and_then(|(_, size)| size.parse::<usize>().ok()) else {
                return Ok(Row { said, held });
            };
            if size > MOST {
                return Err("the mail server sent too much".into());
            }
            held = vec![0; size];
            self.at
                .read_exact(&mut held)
                .map_err(|e| silent(&self.host, &e))?;
        }
    }

    pub fn ask(&mut self, what: &str, literal: Option<&str>) -> Result<Vec<Row>, String> {
        self.count += 1;
        let tag = format!("g{}", self.count);
        let size = literal.map_or(String::new(), |text| format!(" {{{}}}", text.len()));
        self.send(&format!("{tag} {what}{size}\r\n"))?;
        let mut out = Vec::new();
        loop {
            let row = self.row()?;
            if row.said.starts_with('+') {
                self.send(&format!("{}\r\n", literal.unwrap_or("")))?;
            } else if let Some(end) = row.said.strip_prefix(&format!("{tag} ")) {
                return match end.split_once(' ').unwrap_or((end, "")) {
                    ("OK", _) => Ok(out),
                    (_, why) => Err(line(why, 160)),
                };
            } else {
                out.push(row);
            }
        }
    }

    fn send(&mut self, said: &str) -> Result<(), String> {
        let wire = self.at.get_mut();
        let sent = wire.write_all(said.as_bytes()).and_then(|_| wire.flush());
        sent.map_err(|e| format!("{} did not answer: {e}", self.host))
    }

    pub fn examine(&mut self, folder: &str) -> Result<(), String> {
        let said = self.ask(&format!("EXAMINE {}", quoted(folder)), None);
        said.map(|_| ())
            .map_err(|e| format!("the folder {folder} can't be opened: {e}"))
    }

    pub fn all_mail(&mut self) -> String {
        let rows = self.ask("LIST \"\" \"*\"", None).unwrap_or_default();
        let found = rows.iter().find_map(|row| {
            let (flags, rest) = row.said.strip_prefix("* LIST (")?.split_once(") ")?;
            let all = flags
                .split(' ')
                .any(|flag| flag.eq_ignore_ascii_case("\\All"));
            let (_, name) = rest.split_once(' ')?;
            let name = name
                .trim()
                .trim_matches('"')
                .replace("\\\"", "\"")
                .replace("\\\\", "\\");
            all.then_some(name)
        });
        found.unwrap_or_else(|| "INBOX".into())
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.count += 1;
        let _ = self.send(&format!("g{} LOGOUT\r\n", self.count));
    }
}
