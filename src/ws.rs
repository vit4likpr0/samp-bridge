//! Zero-dependency loopback HTTP + RFC 6455 WebSocket server.
//!
//! Implements:
//! - Pure-Rust RFC 3174 SHA-1 and RFC 4648 Base64 for `Sec-WebSocket-Accept`
//! - Strict loopback-only binding (`127.0.0.1`)
//! - `OPTIONS` CORS / Private Network Access preflight
//! - `GET /samp/health` health probe
//! - `GET /samp/live` WebSocket upgrade guarded by `Origin`, `Host`, and RFC 6455 checks

use crate::security::{host_is_loopback, local_cors_headers, origin_allowed, resolve_public_endpoint};
use crate::{BridgeConfig, SessionBackend};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const WS_GUID: &[u8] = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_HTTP_HEADER_BYTES: usize = 8 * 1024;
const MAX_WS_FRAME_BYTES: usize = 16 * 1024;
const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(5);

// ---- Pure-Rust RFC 3174 SHA-1 + RFC 4648 Base64 ----

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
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

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Validates RFC 6455 `Sec-WebSocket-Key` (16-byte nonce -> 24 Base64 chars ending with `==`).
pub fn valid_ws_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == 24
        && bytes[22] == b'='
        && bytes[23] == b'='
        && bytes[..22]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/')
}

/// Computes RFC 6455 `Sec-WebSocket-Accept` from a validated `Sec-WebSocket-Key`.
pub fn ws_accept_key(client_key: &str) -> String {
    let mut buf = Vec::with_capacity(client_key.len() + WS_GUID.len());
    buf.extend_from_slice(client_key.as_bytes());
    buf.extend_from_slice(WS_GUID);
    base64_encode(&sha1(&buf))
}

// ---- RFC 6455 Frame Codec ----

/// Inbound WebSocket message decoded from a masked browser client frame.
#[derive(Debug, PartialEq, Eq)]
pub enum WsFrame {
    Text(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close,
}

/// Upgraded loopback WebSocket connection passed to [`SessionBackend`].
pub struct WsConnection {
    reader: BufReader<TcpStream>,
}

impl WsConnection {
    /// Reads the next masked client WebSocket message (up to 16 KiB).
    pub fn read_frame(&mut self) -> io::Result<WsFrame> {
        read_ws_frame(&mut self.reader, MAX_WS_FRAME_BYTES)
    }

    /// Sends an unmasked server text frame.
    pub fn send_text(&mut self, payload: &[u8]) -> io::Result<()> {
        write_ws_frame(self.reader.get_mut(), 0x1, payload)
    }

    /// Sends an unmasked server pong frame.
    pub fn send_pong(&mut self, payload: &[u8]) -> io::Result<()> {
        write_ws_frame(self.reader.get_mut(), 0xA, payload)
    }

    /// Sends a clean WebSocket close frame.
    pub fn send_close(&mut self) -> io::Result<()> {
        write_ws_frame(self.reader.get_mut(), 0x8, &[])
    }
}

pub fn push_ws_frame(buf: &mut Vec<u8>, opcode: u8, payload: &[u8]) {
    buf.push(0x80 | (opcode & 0x0f));
    if payload.len() < 126 {
        buf.push(payload.len() as u8);
    } else if payload.len() <= u16::MAX as usize {
        buf.push(126);
        buf.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        buf.push(127);
        buf.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    if !payload.is_empty() {
        buf.extend_from_slice(payload);
    }
}

fn write_ws_frame<W: Write>(writer: &mut W, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(payload.len() + 10);
    push_ws_frame(&mut frame, opcode, payload);
    writer.write_all(&frame)?;
    writer.flush()
}

fn read_ws_frame<R: Read>(reader: &mut R, max_bytes: usize) -> io::Result<WsFrame> {
    let mut assembled = Vec::new();
    let mut in_text = false;
    loop {
        let mut head = [0u8; 2];
        reader.read_exact(&mut head)?;
        let fin = (head[0] & 0x80) != 0;
        let rsv = head[0] & 0x70;
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        if rsv != 0 || !masked {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid ws frame header"));
        }
        let len_code = (head[1] & 0x7f) as u64;
        let payload_len: usize = match len_code {
            0..=125 => len_code as usize,
            126 => {
                let mut ext = [0u8; 2];
                reader.read_exact(&mut ext)?;
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                reader.read_exact(&mut ext)?;
                let n = u64::from_be_bytes(ext);
                if n > max_bytes as u64 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "ws payload too large"));
                }
                n as usize
            }
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid ws length")),
        };
        let is_control = opcode >= 0x8;
        if is_control && (!fin || payload_len > 125) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid ws control frame"));
        }
        if !is_control && assembled.len().saturating_add(payload_len) > max_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "ws message exceeds limit"));
        }
        let mut mask = [0u8; 4];
        reader.read_exact(&mut mask)?;
        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            reader.read_exact(&mut payload)?;
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i & 3];
            }
        }
        match opcode {
            0x8 => return Ok(WsFrame::Close),
            0x9 => return Ok(WsFrame::Ping(payload)),
            0xA => {
                if !in_text {
                    return Ok(WsFrame::Pong);
                }
            }
            0x1 => {
                if in_text {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "nested text frame"));
                }
                if fin {
                    return Ok(WsFrame::Text(payload));
                }
                in_text = true;
                assembled = payload;
            }
            0x0 => {
                if !in_text {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected continuation"));
                }
                assembled.extend_from_slice(&payload);
                if fin {
                    return Ok(WsFrame::Text(assembled));
                }
            }
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported ws opcode")),
        }
    }
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &str,
) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n{extra_headers}\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

/// Runs the loopback-only HTTP/WebSocket bridge server until interrupted.
pub fn serve_loopback<B: SessionBackend>(config: BridgeConfig, backend: Arc<B>) -> io::Result<()> {
    if !config.bind.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "samp-bridge refuses to bind to non-loopback addresses",
        ));
    }
    let listener = TcpListener::bind(config.bind)?;
    eprintln!(
        "samp.my Local Bridge listening on http://{} (mode: {})",
        listener.local_addr()?,
        backend.mode_label()
    );
    let config = Arc::new(config);

    for incoming in listener.incoming() {
        let Ok(stream) = incoming else { continue };
        let Ok(peer) = stream.peer_addr() else { continue };
        if !peer.ip().is_loopback() {
            continue;
        }
        let cfg = Arc::clone(&config);
        let be = Arc::clone(&backend);
        std::thread::spawn(move || handle_client(stream, peer, &cfg, be.as_ref()));
    }
    Ok(())
}

fn handle_client<B: SessionBackend>(
    stream: TcpStream,
    peer: SocketAddr,
    config: &BridgeConfig,
    backend: &B,
) {
    let _ = stream.set_read_timeout(Some(HTTP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_IO_TIMEOUT));
    let _ = stream.set_nodelay(true);

    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0
        || request_line.len() > MAX_HTTP_HEADER_BYTES
    {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    if method.is_empty() || path.is_empty() {
        let mut s = reader.into_inner();
        write_http_response(&mut s, "400 Bad Request", "text/plain", b"Bad Request", "");
        return;
    }

    let mut headers: HashMap<String, String> = HashMap::new();
    let mut total_bytes = request_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap_or(0);
        if n == 0 {
            let mut s = reader.into_inner();
            write_http_response(&mut s, "400 Bad Request", "text/plain", b"Bad Request", "");
            return;
        }
        total_bytes += n;
        if total_bytes > MAX_HTTP_HEADER_BYTES {
            let mut s = reader.into_inner();
            write_http_response(&mut s, "431 Request Header Fields Too Large", "text/plain", b"", "");
            return;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let host = headers.get("host").map(String::as_str).unwrap_or("");
    let origin = headers.get("origin").map(String::as_str).unwrap_or("");

    if !host_is_loopback(host) {
        let mut s = reader.into_inner();
        write_http_response(&mut s, "403 Forbidden", "text/plain", b"Forbidden", "");
        return;
    }

    if method == "OPTIONS" {
        let extra = local_cors_headers(origin, peer.ip(), &config.allowed_origins);
        let mut s = reader.into_inner();
        if extra.is_empty() {
            write_http_response(&mut s, "403 Forbidden", "text/plain", b"Forbidden", "");
        } else {
            write_http_response(&mut s, "204 No Content", "text/plain", b"", &extra);
        }
        return;
    }

    if method == "GET" && path == "/samp/health" {
        let body = format!(
            "{{\"ok\":true,\"local_bridge\":true,\"mode\":\"{}\"}}",
            backend.mode_label()
        );
        let extra = local_cors_headers(origin, peer.ip(), &config.allowed_origins);
        let mut s = reader.into_inner();
        write_http_response(&mut s, "200 OK", "application/json", body.as_bytes(), &extra);
        return;
    }

    if method != "GET" || path != "/samp/live" {
        let mut s = reader.into_inner();
        let status = if path.starts_with("/samp/live?") {
            "400 Bad Request"
        } else {
            "404 Not Found"
        };
        write_http_response(&mut s, status, "text/plain", b"", "");
        return;
    }

    let ws_key = headers.get("sec-websocket-key").map(String::as_str).unwrap_or("");
    let ws_ver = headers
        .get("sec-websocket-version")
        .map(String::as_str)
        .unwrap_or("");
    let upgrade = headers.get("upgrade").map(String::as_str).unwrap_or("");

    if !upgrade.eq_ignore_ascii_case("websocket")
        || ws_ver != "13"
        || !valid_ws_key(ws_key)
        || !origin_allowed(origin, peer.ip(), &config.allowed_origins)
    {
        let mut s = reader.into_inner();
        write_http_response(&mut s, "403 Forbidden", "text/plain", b"Forbidden", "");
        return;
    }

    let accept = ws_accept_key(ws_key);
    let handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if reader.get_mut().write_all(handshake.as_bytes()).is_err()
        || reader.get_mut().flush().is_err()
    {
        return;
    }

    let _ = reader.get_mut().set_read_timeout(None);
    let _ = reader.get_mut().set_write_timeout(Some(Duration::from_secs(10)));
    backend.handle_session(WsConnection { reader }, resolve_public_endpoint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_key_vector() {
        // RFC 6455 Section 1.3 canonical test vector
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        assert!(valid_ws_key(key));
        assert_eq!(ws_accept_key(key), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn rejects_invalid_ws_keys() {
        assert!(!valid_ws_key(""));
        assert!(!valid_ws_key("short=="));
        assert!(!valid_ws_key("dGhlIHNhbXBsZSBub25jZQ=x"));
        assert!(!valid_ws_key("dGhlIHNhbXBsZSBub25jZ==="));
    }

    #[test]
    fn decodes_masked_client_text_frame() {
        let mask = [0x37u8, 0xfa, 0x21, 0x3d];
        let plain = b"Hello";
        let mut wire = vec![0x81, 0x80 | (plain.len() as u8)];
        wire.extend_from_slice(&mask);
        for (i, b) in plain.iter().enumerate() {
            wire.push(b ^ mask[i & 3]);
        }
        let mut cursor = io::Cursor::new(wire);
        let frame = read_ws_frame(&mut cursor, 1024).unwrap();
        assert_eq!(frame, WsFrame::Text(plain.to_vec()));
    }
}
