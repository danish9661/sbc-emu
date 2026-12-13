//! Native `--net gateway` uplink: a minimal RFC 6455 WebSocket client (std
//! only, no new dependencies) bridging the guest NIC's raw Ethernet frames
//! to the OpenHW unified gateway's `/api/network-gateway` room, exactly
//! like `web/worker.js` does in the browser. One bridge = one gateway room
//! (`?sessionId=sbc-…`), so concurrent guests never share a broadcast
//! domain; the gateway leases each room's guest from its DHCP pool and
//! NATs outbound traffic to the host network.
//!
//! Failure is never fatal to the emulator: if the gateway is unreachable
//! the bridge refuses to start (the caller logs it and the guest runs with
//! no network services answered — DHCP simply times out in the guest), and
//! if it drops mid-run the caller turns its `VirtualNet.bridge` flag off.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// Persona of one gateway connection.
pub struct GatewayBridge {
    tx: mpsc::SyncSender<Vec<u8>>,
    rx: mpsc::Receiver<Vec<u8>>,
    alive: Arc<AtomicBool>,
    shutdown: Option<TcpStream>,
    pub session_id: String,
    pub url: String,
    announced_dead: bool,
}

fn rand_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut buf);
        return buf;
    }
    // Fallback: xorshift seeded from time + pid (host-side nonce only).
    let mut s = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9e37)
        ^ (std::process::id() as u64) << 32) | 1;
    for b in &mut buf {
        s ^= s << 13; s ^= s >> 7; s ^= s << 17;
        *b = (s >> 32) as u8;
    }
    buf
}

pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Split `ws://host[:port][/path][?query]` into (host, port, path+query).
pub fn parse_ws_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url.strip_prefix("ws://").ok_or_else(|| format!("{url}: only ws:// URLs are supported by the native gateway bridge (use a local ws:// gateway)"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/api/network-gateway"),
    };
    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[') {
        // [ipv6]:port
        let end = stripped.find(']').ok_or_else(|| format!("{url}: bad [host]"))?;
        let host = stripped[..end].to_string();
        let port = stripped[end + 1..].strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(80);
        (host, port)
    } else if let Some((h, p)) = hostport.rsplit_once(':') {
        (h.to_string(), p.parse().map_err(|_| format!("{url}: bad port"))?)
    } else {
        (hostport.to_string(), 80)
    };
    Ok((host, port, if path.is_empty() { "/api/network-gateway".to_string() } else { path.to_string() }))
}

/// Encode one client WebSocket frame (FIN set, masked with `mask`).
pub fn encode_ws_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0x80 | opcode];
    let len = payload.len() as u64;
    if len < 126 {
        out.push(0x80 | len as u8);
    } else if len <= 0xffff {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&len.to_be_bytes());
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

/// Read one WebSocket frame (client- or server-shaped) from `r`.
/// Returns (opcode, payload); oversized frames are reported as (0, vec![])
/// after being drained so callers can drop them and stay in sync.
pub fn read_ws_frame<R: Read>(r: &mut R) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 2];
    match r.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let fin = head[0] & 0x80 != 0;
    let opcode = head[0] & 0x0f;
    let masked = head[1] & 0x80 != 0;
    let mut len = (head[1] & 0x7f) as u64;
    if len == 126 {
        let mut b = [0u8; 2];
        r.read_exact(&mut b)?;
        len = u16::from_be_bytes(b) as u64;
    } else if len == 127 {
        let mut b = [0u8; 8];
        r.read_exact(&mut b)?;
        len = u64::from_be_bytes(b);
    }
    let mut mask = [0u8; 4];
    if masked { r.read_exact(&mut mask)?; }
    if len > 1_048_576 {
        // Drain and drop: keeps the stream in sync, bounds memory.
        let mut sink = [0u8; 4096];
        let mut left = len;
        while left > 0 {
            let n = r.read(&mut sink[..left.min(4096) as usize])?;
            if n == 0 { return Ok(None); }
            left -= n as u64;
        }
        return Ok(Some((0, Vec::new())));
    }
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() { *b ^= mask[i % 4]; }
    }
    let _ = fin;
    Ok(Some((opcode, payload)))
}

impl GatewayBridge {
    /// Connect to `base_url` (a `ws://…/api/network-gateway` URL, with or
    /// without a sessionId) in a fresh unique room.
    pub fn connect(base_url: &str) -> Result<Self, String> {
        let (host, port, path) = parse_ws_url(base_url)?;
        let addr = (host.as_str(), port).to_socket_addrs()
            .map_err(|e| format!("{base_url}: cannot resolve {host}:{port}: {e}"))?
            .next().ok_or_else(|| format!("{base_url}: no address for {host}:{port}"))?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
            .map_err(|e| format!("{base_url}: connect failed: {e}"))?;
        stream.set_nodelay(true).ok();
        let nonce = base64_encode(&rand_bytes(16));
        // 96 bits of /dev/urandom entropy: the sessionId is the room's
        // only credential, so it must not be guessable from pid+time.
        let session_id = format!("sbc-{}-{}", std::process::id(),
            rand_bytes(12).iter().map(|b| format!("{b:02x}")).collect::<String>());
        let sep = if path.contains('?') { "&" } else { "?" };
        let full_path = format!("{path}{sep}sessionId={session_id}");
        let req = format!("GET {full_path} HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n\r\n");
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        stream.write_all(req.as_bytes()).map_err(|e| format!("{base_url}: handshake write: {e}"))?;
        // Read the 101 response byte-wise so no frame bytes are buffered away.
        let mut resp = Vec::new();
        let mut byte = [0u8; 1];
        while !resp.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).map_err(|e| format!("{base_url}: handshake read: {e}"))? == 0 {
                return Err(format!("{base_url}: gateway closed during handshake"));
            }
            resp.push(byte[0]);
            if resp.len() > 8192 { return Err(format!("{base_url}: handshake response too large")); }
        }
        let status = String::from_utf8_lossy(&resp);
        if !status.starts_with("HTTP/1.1 101") {
            return Err(format!("{base_url}: gateway refused the upgrade: {}", status.lines().next().unwrap_or("?")));
        }
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok();

        let read_stream = stream.try_clone().map_err(|e| format!("{base_url}: {e}"))?;
        let shutdown = stream.try_clone().ok();
        let write_stream = Arc::new(Mutex::new(stream));
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, rx_writer) = mpsc::sync_channel::<Vec<u8>>(512);
        let (tx_reader, rx) = mpsc::sync_channel::<Vec<u8>>(512);

        {
            let alive = alive.clone();
            let ws = write_stream.clone();
            std::thread::spawn(move || {
                while let Ok(frame) = rx_writer.recv() {
                    if frame.len() > 4096 { continue; }
                    let mask: [u8; 4] = rand_bytes(4).try_into().unwrap();
                    let encoded = encode_ws_frame(2, &frame, mask);
                    let mut s = ws.lock().unwrap();
                    if s.write_all(&encoded).is_err() { alive.store(false, Ordering::Relaxed); break; }
                }
                alive.store(false, Ordering::Relaxed);
            });
        }
        {
            let alive = alive.clone();
            let ws = write_stream.clone();
            std::thread::spawn(move || {
                let mut r = read_stream;
                let mut frag: Vec<u8> = Vec::new();
                let mut frag_active = false;
                loop {
                    match read_ws_frame(&mut r) {
                        Ok(Some((op, payload))) => match op {
                            0 => { // continuation
                                if frag_active { frag.extend_from_slice(&payload); if frag.len() <= 16_384 { let _ = tx_reader.try_send(std::mem::take(&mut frag)); } else { frag.clear(); } frag_active = false; }
                            }
                            1 => { // text control (BOARD_IP:… etc.)
                                eprintln!("[gateway] {}", String::from_utf8_lossy(&payload));
                            }
                            2 => {
                                if payload.len() <= 16_384 { let _ = tx_reader.try_send(payload); }
                            }
                            8 => break,
                            9 => { // ping -> pong
                                let mask: [u8; 4] = rand_bytes(4).try_into().unwrap();
                                let encoded = encode_ws_frame(0xA, &payload, mask);
                                let mut s = ws.lock().unwrap();
                                let _ = s.write_all(&encoded);
                            }
                            _ => {}
                        },
                        Ok(None) => break,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                            if !alive.load(Ordering::Relaxed) { break; }
                        }
                        Err(_) => break,
                    }
                }
                alive.store(false, Ordering::Relaxed);
            });
        }

        Ok(GatewayBridge { tx, rx, alive, shutdown, session_id, url: base_url.to_string(), announced_dead: false })
    }

    pub fn is_alive(&self) -> bool { self.alive.load(Ordering::Relaxed) }

    /// Pump one slice: guest egress frames → gateway, gateway frames → guest.
    /// Returns true exactly once, on the slice where the link is first
    /// noticed dead, so the caller can fail the guest network cleanly.
    pub fn pump(&mut self, net: &mut sbc_net::net::VirtualNet) -> bool {
        if !self.is_alive() {
            if self.announced_dead { return false; }
            self.announced_dead = true;
            return true;
        }
        for frame in net.egress.drain(..) {
            if self.tx.try_send(frame).is_err() && !self.is_alive() {
                self.announced_dead = true;
                return true;
            }
        }
        while let Ok(frame) = self.rx.try_recv() {
            net.external_in(&frame);
        }
        false
    }

    pub fn close(&mut self) {
        self.alive.store(false, Ordering::Relaxed);
        if let Some(s) = self.shutdown.take() { let _ = s.shutdown(std::net::Shutdown::Both); }
    }
}

impl Drop for GatewayBridge {
    fn drop(&mut self) { self.close(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn url_and_base64_parse() {
        assert_eq!(parse_ws_url("ws://127.0.0.1:5109/api/network-gateway").unwrap(),
                   ("127.0.0.1".to_string(), 5109, "/api/network-gateway".to_string()));
        assert_eq!(parse_ws_url("ws://localhost/api/network-gateway?x=1").unwrap().1, 80);
        assert!(parse_ws_url("wss://127.0.0.1:5030/api/network-gateway").is_err());
        assert_eq!(base64_encode(&[0, 1, 2]), "AAEC");
        assert_eq!(base64_encode(&[255]), "/w==");
    }

    #[test]
    fn frame_roundtrip_masked_and_plain() {
        let enc = encode_ws_frame(2, b"hello", [1, 2, 3, 4]);
        let mut cur = Cursor::new(enc);
        assert_eq!(read_ws_frame(&mut cur).unwrap(), Some((2, b"hello".to_vec())));
        // server-shaped: unmasked, 126 length form
        let mut raw = vec![0x82u8, 126, 0, 4, 1, 2, 3, 4];
        let mut cur = Cursor::new(raw.clone());
        assert_eq!(read_ws_frame(&mut cur).unwrap(), Some((2, vec![1, 2, 3, 4])));
        raw = vec![0x89, 0];
        let mut cur = Cursor::new(raw);
        assert_eq!(read_ws_frame(&mut cur).unwrap(), Some((9, Vec::new())));
    }
}
