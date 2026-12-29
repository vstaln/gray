use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::json;

const MAX_HEAD: usize = 1 << 20;

pub(crate) struct Request {
    pub line: String,
    pub authorization: String,
    pub session: Option<String>,
    pub isolated: bool,
    pub declared_len: usize,
    pub body: Vec<u8>,
}

pub(crate) fn read_request(s: &mut TcpStream, max_body: usize) -> Option<Request> {
    let mut buf = vec![0u8; 65536];
    let mut body = Vec::new();
    let head_end = loop {
        let n = s.read(&mut buf).ok().filter(|n| *n > 0)?;
        body.extend_from_slice(&buf[..n]);
        if let Some(at) = body.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if body.len() > MAX_HEAD {
            return None;
        }
    };
    let head: Vec<u8> = body.drain(..head_end).collect();
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.lines();
    let line = lines.next().unwrap_or_default().to_string();
    let mut authorization = String::new();
    let mut session = None;
    let mut isolated = false;
    let mut declared_len = 0;
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        if name.eq_ignore_ascii_case("content-length") {
            declared_len = value.trim().parse().unwrap_or(0);
        } else if name.eq_ignore_ascii_case("authorization") {
            authorization = value.trim().to_string();
        } else if name.eq_ignore_ascii_case("session-id") {
            session = Some(value.trim().to_string()).filter(|id| !id.is_empty());
        } else if name.eq_ignore_ascii_case("x-gray-isolated") {
            isolated = value.trim() == "1";
        }
    }
    while body.len() < declared_len.min(max_body) {
        let n = s.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    Some(Request {
        line,
        authorization,
        session,
        isolated,
        declared_len,
        body,
    })
}

pub(crate) fn write_json(s: &mut TcpStream, code: u16, body: &[u8]) {
    let reason = match code {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
}

pub(crate) fn refuse(s: &mut TcpStream, code: u16, message: &str) {
    let kind = match code {
        401 | 403 => "authentication_error",
        ..500 => "invalid_request_error",
        _ => "server_error",
    };
    let body = json!({"type": "error", "error": {"type": kind, "message": message}});
    write_json(s, code, body.to_string().as_bytes());
}
