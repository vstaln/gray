use anyhow::Context as _;
use base64::Engine as _;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_HEADERS: usize = 64 * 1024;
const MAX_BODY: usize = 32 * 1024 * 1024;
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

pub(super) struct HttpRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub leftover: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn header_values(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

pub(super) async fn read_http_request(
    stream: &mut TcpStream,
) -> anyhow::Result<Option<HttpRequest>> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() >= MAX_HEADERS {
            anyhow::bail!("HTTP headers too large");
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            anyhow::bail!("unexpected EOF reading HTTP headers");
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let head = std::str::from_utf8(&buf[..header_end]).context("invalid UTF-8 in HTTP headers")?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().context("missing HTTP request line")?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().context("missing HTTP method")?.to_string();
    let target = parts.next().context("missing HTTP target")?;
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };

    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }

    let rest = buf[header_end + 4..].to_vec();
    let content_len = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    anyhow::ensure!(content_len <= MAX_BODY, "HTTP body too large");

    let (body, leftover) = if content_len > 0 {
        let mut body = Vec::with_capacity(content_len);
        if rest.len() >= content_len {
            body.extend_from_slice(&rest[..content_len]);
            (body, rest[content_len..].to_vec())
        } else {
            body.extend_from_slice(&rest);
            let mut remaining = content_len - body.len();
            while remaining > 0 {
                let to_read = remaining.min(chunk.len());
                let n = stream.read(&mut chunk[..to_read]).await?;
                if n == 0 {
                    anyhow::bail!("unexpected EOF reading HTTP body");
                }
                body.extend_from_slice(&chunk[..n]);
                remaining -= n;
            }
            (body, Vec::new())
        }
    } else {
        (Vec::new(), rest)
    };

    Ok(Some(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
        leftover,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub(super) async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

pub(super) fn accept_key(key: &str) -> String {
    let mut input = Vec::with_capacity(key.len() + WS_GUID.len());
    input.extend_from_slice(key.trim().as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    let digest = sha1(&input);
    base64::engine::general_purpose::STANDARD.encode(digest)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for block in padded.as_chunks::<64>().0 {
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let o = i * 4;
            *word = u32::from_be_bytes([block[o], block[o + 1], block[o + 2], block[o + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub(super) enum WsMessage {
    Text(String),
    Ping(Vec<u8>),
    Close,
}

pub(super) struct WsReader {
    stream: OwnedReadHalf,
    buf: Vec<u8>,
    pos: usize,
    fragment: Vec<u8>,
    fragmenting: bool,
}

impl WsReader {
    pub fn new(stream: OwnedReadHalf, leftover: Vec<u8>) -> Self {
        Self {
            stream,
            buf: leftover,
            pos: 0,
            fragment: Vec::new(),
            fragmenting: false,
        }
    }

    async fn read_exact_bytes(&mut self, len: usize) -> std::io::Result<Option<Vec<u8>>> {
        let mut out = vec![0u8; len];
        let mut filled = 0;
        if self.pos < self.buf.len() {
            let avail = (self.buf.len() - self.pos).min(len);
            out[..avail].copy_from_slice(&self.buf[self.pos..self.pos + avail]);
            self.pos += avail;
            filled += avail;
            if self.pos == self.buf.len() {
                self.buf.clear();
                self.pos = 0;
            }
        }
        while filled < len {
            let n = self.stream.read(&mut out[filled..]).await?;
            if n == 0 {
                return if filled == 0 {
                    Ok(None)
                } else {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "truncated WebSocket frame",
                    ))
                };
            }
            filled += n;
        }
        Ok(Some(out))
    }

    pub async fn next_message(&mut self) -> anyhow::Result<Option<WsMessage>> {
        loop {
            let Some(head) = self.read_exact_bytes(2).await? else {
                return Ok(None);
            };
            let fin = (head[0] & 0x80) != 0;
            let opcode = head[0] & 0x0F;
            let masked = (head[1] & 0x80) != 0;
            let len7 = (head[1] & 0x7F) as u64;
            let payload_len = match len7 {
                0..=125 => len7 as usize,
                126 => {
                    let ext = self
                        .read_exact_bytes(2)
                        .await?
                        .context("truncated extended length")?;
                    u16::from_be_bytes([ext[0], ext[1]]) as usize
                }
                127 => {
                    let ext = self
                        .read_exact_bytes(8)
                        .await?
                        .context("truncated 64-bit length")?;
                    let raw = u64::from_be_bytes([
                        ext[0], ext[1], ext[2], ext[3], ext[4], ext[5], ext[6], ext[7],
                    ]);
                    anyhow::ensure!(raw <= MAX_MESSAGE as u64, "WebSocket frame too large");
                    raw as usize
                }
                _ => unreachable!(),
            };
            anyhow::ensure!(payload_len <= MAX_MESSAGE, "WebSocket frame too large");

            let mask = if masked {
                let m = self
                    .read_exact_bytes(4)
                    .await?
                    .context("truncated WebSocket mask")?;
                Some([m[0], m[1], m[2], m[3]])
            } else {
                None
            };

            let mut payload = if payload_len > 0 {
                self.read_exact_bytes(payload_len)
                    .await?
                    .context("truncated WebSocket payload")?
            } else {
                Vec::new()
            };
            if let Some(m) = mask {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= m[i & 3];
                }
            }

            match opcode {
                0x8 => return Ok(Some(WsMessage::Close)),
                0x9 => return Ok(Some(WsMessage::Ping(payload))),
                0xA => continue,
                0x1 | 0x2 => {
                    if fin && !self.fragmenting {
                        if let Ok(text) = String::from_utf8(payload) {
                            return Ok(Some(WsMessage::Text(text)));
                        }
                        continue;
                    }
                    self.fragment.clear();
                    self.fragment.extend_from_slice(&payload);
                    self.fragmenting = true;
                }
                0x0 if self.fragmenting => {
                    anyhow::ensure!(
                        self.fragment.len() + payload.len() <= MAX_MESSAGE,
                        "fragmented WebSocket message too large"
                    );
                    self.fragment.extend_from_slice(&payload);
                    if fin {
                        self.fragmenting = false;
                        let assembled = std::mem::take(&mut self.fragment);
                        if let Ok(text) = String::from_utf8(assembled) {
                            return Ok(Some(WsMessage::Text(text)));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) struct WsWriter {
    stream: OwnedWriteHalf,
}

impl WsWriter {
    pub fn new(stream: OwnedWriteHalf) -> Self {
        Self { stream }
    }

    pub async fn send_text(&mut self, text: &str) -> std::io::Result<()> {
        self.write_frame(0x1, text.as_bytes()).await
    }

    pub async fn send_pong(&mut self, payload: &[u8]) -> std::io::Result<()> {
        self.write_frame(0xA, payload).await
    }

    pub async fn send_close(&mut self) -> std::io::Result<()> {
        self.write_frame(0x8, &[]).await
    }

    async fn write_frame(&mut self, opcode: u8, payload: &[u8]) -> std::io::Result<()> {
        let mut head = Vec::with_capacity(10);
        head.push(0x80 | opcode);
        let len = payload.len();
        if len < 126 {
            head.push(len as u8);
        } else if len <= u16::MAX as usize {
            head.push(126);
            head.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            head.push(127);
            head.extend_from_slice(&(len as u64).to_be_bytes());
        }
        self.stream.write_all(&head).await?;
        if !payload.is_empty() {
            self.stream.write_all(payload).await?;
        }
        self.stream.flush().await
    }
}
