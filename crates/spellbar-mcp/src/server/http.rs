//! Just enough HTTP/1.1 for the server: one request per connection, bodies by
//! `Content-Length`.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;

use serde_json::Value;

/// The longest request head, in bytes.
const MAX_HEAD: usize = 64 * 1024;
/// The largest request body, in bytes.
const MAX_BODY: usize = 4 * 1024 * 1024;

/// A request.
#[derive(Debug)]
pub(super) struct HttpRequest {
    pub method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    /// Reads a request; an `Err` is the answer to send instead.
    pub fn read(stream: &mut TcpStream) -> Result<Self, HttpResponse> {
        let mut reader = BufReader::new(stream);
        let mut head = 0;
        let mut line = String::new();
        let mut next_line = |line: &mut String| -> Result<(), HttpResponse> {
            line.clear();
            let read = reader
                .by_ref()
                .take((MAX_HEAD - head) as u64)
                .read_line(line)
                .map_err(|_| HttpResponse::text(400, "Unreadable request"))?;
            head += read;
            if read == 0 || head >= MAX_HEAD {
                return Err(HttpResponse::text(400, "Incomplete request"));
            }
            Ok(())
        };
        next_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
            return Err(HttpResponse::text(400, "Bad request line"));
        };
        let method = method.to_owned();
        let path = target.split('?').next().unwrap_or(target).to_owned();
        let mut headers = Vec::new();
        loop {
            next_line(&mut line)?;
            let text = line.trim_end_matches(['\r', '\n']);
            if text.is_empty() {
                break;
            }
            if let Some((name, value)) = text.split_once(':') {
                headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
            }
        }
        let mut request = Self {
            method,
            path,
            headers,
            body: Vec::new(),
        };
        if request
            .header("transfer-encoding")
            .is_some_and(|value| !value.eq_ignore_ascii_case("identity"))
        {
            return Err(HttpResponse::text(411, "Send a Content-Length"));
        }
        let length = match request.header("content-length") {
            Some(value) => value
                .parse::<usize>()
                .map_err(|_| HttpResponse::text(400, "Bad Content-Length"))?,
            None => 0,
        };
        if length > MAX_BODY {
            return Err(HttpResponse::text(413, "The request is too large"));
        }
        request.body = vec![0; length];
        reader
            .read_exact(&mut request.body)
            .map_err(|_| HttpResponse::text(400, "Incomplete body"))?;
        Ok(request)
    }

    /// A header's value, by its lowercase name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A response.
#[derive(Debug)]
pub(super) struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        421 => "Misdirected Request",
        _ => "Error",
    }
}

impl HttpResponse {
    pub fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn text(status: u16, text: &str) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
            body: text.as_bytes().to_vec(),
        }
    }

    pub fn json(value: &Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn write(&self, stream: &mut TcpStream) -> io::Result<()> {
        let mut head = format!("HTTP/1.1 {} {}\r\n", self.status, reason(self.status));
        for (name, value) in &self.headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("Content-Length: ");
        head.push_str(&self.body.len().to_string());
        head.push_str("\r\nConnection: close\r\n\r\n");
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)?;
        stream.flush()
    }
}
