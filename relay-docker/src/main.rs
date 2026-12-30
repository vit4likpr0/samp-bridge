//! Open-source stateless WebRTC DataChannel (UDP) + Raw Binary WebSocket relay
//! for open.mp / SA-MP 0.3.7 server owners connecting players from https://samp.my.
//!
//! Architecture:
//!   Browser (`samp_proto.wasm` handles all RakNet/SA-MP logic)
//!     ├── Primary:  WebRTC unreliable/unordered DataChannel (`POST /samp/rtc` + UDP :8791)
//!     └── Fallback: Raw Binary WebSocket (`GET /samp/udp`) when ISP blocks UDP
//!   Relay (this binary):
//!     └── Stateless byte-forwarder strictly locked to `SAMP_FIXED_TARGET` (e.g. `127.0.0.1:7777`).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::stream;
use rand::RngExt;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{mpsc, watch};
use webrtc_unreliable::{MessageType, SessionEndpoint};

const WS_GUID: &[u8] = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const BIND_MAGIC: &[u8; 4] = b"SRP\x01";
const ACK_PACKET: &[u8; 5] = b"SRP\x02\x01";
const UPDATE_KICK_PACKET: &[u8; 5] = b"SRP\x03\x01";
const PENDING_TTL: Duration = Duration::from_secs(20);
const IDLE_TTL: Duration = Duration::from_secs(90);
const MAX_UDP_DATAGRAM: usize = 2048;
const MAX_HTTP_BYTES: usize = 65536;

struct Config {
    listen: SocketAddr,
    fixed_target: SocketAddrV4,
    advertise_ip: Ipv4Addr,
    allowed_origins: Vec<String>,
    rtc_listen: Option<SocketAddr>,
    rtc_public: Option<SocketAddr>,
    max_clients: usize,
    max_per_ip: usize,
}

impl Config {
    fn from_env() -> Result<Self, String> {
        let listen: SocketAddr = env_or("SAMP_LISTEN", "127.0.0.1:8789")
            .parse()
            .map_err(|e| format!("Invalid SAMP_LISTEN: {e}"))?;
        let fixed_target: SocketAddrV4 = env_or("SAMP_FIXED_TARGET", "127.0.0.1:7777")
            .parse()
            .map_err(|e| format!("Invalid SAMP_FIXED_TARGET (must be IPv4:port): {e}"))?;
        let allowed_origins: Vec<String> = env_or("SAMP_ALLOWED_ORIGINS", "https://samp.my")
            .split(',')
            .map(|s| s.trim().trim_end_matches('/').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let rtc_public: Option<SocketAddr> = match std::env::var("SAMP_RTC_PUBLIC") {
            Ok(v) if !v.trim().is_empty() => Some(
                v.trim()
                    .parse()
                    .map_err(|e| format!("Invalid SAMP_RTC_PUBLIC: {e}"))?,
            ),
            _ => None,
        };
        let rtc_listen: Option<SocketAddr> = if rtc_public.is_some() {
            Some(
                env_or("SAMP_RTC_LISTEN", "0.0.0.0:8791")
                    .parse()
                    .map_err(|e| format!("Invalid SAMP_RTC_LISTEN: {e}"))?,
            )
        } else {
            None
        };
        let advertise_ip = match rtc_public {
            Some(SocketAddr::V4(v4)) => *v4.ip(),
            _ => *fixed_target.ip(),
        };
        let max_clients = env_or("SAMP_MAX_CLIENTS", "5000")
            .parse::<usize>()
            .unwrap_or(5000)
            .clamp(1, 50_000);
        let max_per_ip = env_or("SAMP_MAX_PER_IP", "8")
            .parse::<usize>()
            .unwrap_or(8)
            .clamp(1, 512);
        Ok(Self {
            listen,
            fixed_target,
            advertise_ip,
            allowed_origins,
            rtc_listen,
            rtc_public,
            max_clients,
            max_per_ip,
        })
    }

    fn origin_allowed(&self, origin: Option<&str>) -> bool {
        let Some(orig) = origin else {
            return self.allowed_origins.is_empty();
        };
        let clean = orig.trim().trim_end_matches('/').to_ascii_lowercase();
        self.allowed_origins.iter().any(|a| a == "*" || a == &clean)
    }
}

fn env_or(key: &str, default: &str) -> String {
    match std::env::var(key) {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => default.to_string(),
    }
}

struct IpLimiter {
    max_clients: usize,
    max_per_ip: usize,
    inner: Mutex<LimiterState>,
}

struct LimiterState {
    total: usize,
    by_ip: HashMap<IpAddr, usize>,
}

struct SlotLease {
    limiter: Arc<IpLimiter>,
    ip: IpAddr,
}

impl Drop for SlotLease {
    fn drop(&mut self) {
        let mut g = self.limiter.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.total = g.total.saturating_sub(1);
        if let Some(c) = g.by_ip.get_mut(&self.ip) {
            *c = c.saturating_sub(1);
            if *c == 0 {
                g.by_ip.remove(&self.ip);
            }
        }
    }
}

impl IpLimiter {
    fn new(max_clients: usize, max_per_ip: usize) -> Arc<Self> {
        Arc::new(Self {
            max_clients,
            max_per_ip,
            inner: Mutex::new(LimiterState {
                total: 0,
                by_ip: HashMap::new(),
            }),
        })
    }

    fn acquire(self: &Arc<Self>, ip: IpAddr) -> Option<SlotLease> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.total >= self.max_clients {
            return None;
        }
        let used = g.by_ip.get(&ip).copied().unwrap_or(0);
        if used >= self.max_per_ip {
            return None;
        }
        g.total += 1;
        *g.by_ip.entry(ip).or_insert(0) += 1;
        Some(SlotLease {
            limiter: Arc::clone(self),
            ip,
        })
    }

    fn active_total(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).total
    }
}

struct PendingRtc {
    target: SocketAddrV4,
    client_ip: IpAddr,
    created: Instant,
}

struct ActiveRtcPeer {
    udp_tx: mpsc::Sender<Vec<u8>>,
    last_rx: Instant,
    task: tokio::task::JoinHandle<()>,
    _lease: SlotLease,
}

struct RtcHub {
    endpoint: Mutex<SessionEndpoint>,
    pending: Arc<Mutex<HashMap<[u8; 16], PendingRtc>>>,
    active_count: Arc<AtomicUsize>,
}

impl RtcHub {
    async fn start(
        listen_addr: SocketAddr,
        public_addr: SocketAddr,
        limiter: Arc<IpLimiter>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> std::io::Result<Arc<Self>> {
        let mut server = webrtc_unreliable::tokio::new_server(listen_addr, public_addr)?;
        let endpoint = server.session_endpoint();
        let pending: Arc<Mutex<HashMap<[u8; 16], PendingRtc>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let active_count = Arc::new(AtomicUsize::new(0));
        let hub = Arc::new(Self {
            endpoint: Mutex::new(endpoint),
            pending: Arc::clone(&pending),
            active_count: Arc::clone(&active_count),
        });

        let pending_bg = Arc::clone(&pending);
        let count_bg = Arc::clone(&active_count);
        tokio::spawn(async move {
            let (to_rtc_tx, mut to_rtc_rx) = mpsc::channel::<(SocketAddr, Vec<u8>)>(4096);
            let mut peers: HashMap<SocketAddr, ActiveRtcPeer> = HashMap::new();
            let mut cleanup = tokio::time::interval(Duration::from_secs(5));
            cleanup.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

            enum Action {
                Shutdown,
                SendToRtc(SocketAddr, Vec<u8>),
                Recv(SocketAddr, Vec<u8>),
                Cleanup,
                None,
            }

            loop {
                let action = tokio::select! {
                    biased;
                    _ = async {
                        while !*shutdown_rx.borrow() {
                            if shutdown_rx.changed().await.is_err() {
                                std::future::pending::<()>().await;
                            }
                        }
                    } => Action::Shutdown,
                    Some((addr, data)) = to_rtc_rx.recv() => Action::SendToRtc(addr, data),
                    res = server.recv() => match res {
                        Ok(msg) => Action::Recv(msg.remote_addr, msg.message.as_ref().to_vec()),
                        Err(_) => Action::None,
                    },
                    _ = cleanup.tick() => Action::Cleanup,
                };

                match action {
                    Action::Shutdown => {
                        for (addr, peer) in peers.drain() {
                            let _ = server
                                .send(UPDATE_KICK_PACKET, MessageType::Binary, &addr)
                                .await;
                            peer.task.abort();
                        }
                        count_bg.store(0, Ordering::Relaxed);
                        break;
                    }
                    Action::SendToRtc(addr, data) => {
                        if peers.contains_key(&addr) {
                            let _ = server.send(&data, MessageType::Binary, &addr).await;
                        }
                    }
                    Action::Recv(remote, bytes) => {
                        if bytes.len() == 20 && &bytes[..4] == BIND_MAGIC {
                            let mut token = [0u8; 16];
                            token.copy_from_slice(&bytes[4..20]);
                            if peers.contains_key(&remote) {
                                let _ = server.send(ACK_PACKET, MessageType::Binary, &remote).await;
                                continue;
                            }
                            let spec = {
                                let mut g = pending_bg.lock().unwrap_or_else(|e| e.into_inner());
                                g.remove(&token)
                            };
                            if let Some(spec) = spec {
                                if spec.created.elapsed() <= PENDING_TTL {
                                    if let Some(lease) = limiter.acquire(spec.client_ip) {
                                        if let Some(active) = spawn_rtc_udp_pipe(
                                            spec.target,
                                            remote,
                                            to_rtc_tx.clone(),
                                            lease,
                                        )
                                        .await
                                        {
                                            peers.insert(remote, active);
                                            count_bg.store(peers.len(), Ordering::Relaxed);
                                            let _ = server
                                                .send(ACK_PACKET, MessageType::Binary, &remote)
                                                .await;
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        if bytes.len() <= MAX_UDP_DATAGRAM {
                            if let Some(peer) = peers.get_mut(&remote) {
                                peer.last_rx = Instant::now();
                                let _ = peer.udp_tx.try_send(bytes);
                            }
                        }
                    }
                    Action::Cleanup => {
                        let now = Instant::now();
                        {
                            let mut g = pending_bg.lock().unwrap_or_else(|e| e.into_inner());
                            g.retain(|_, v| now.duration_since(v.created) <= PENDING_TTL);
                        }
                        let stale: Vec<SocketAddr> = peers
                            .iter()
                            .filter(|(_, p)| {
                                now.duration_since(p.last_rx) > IDLE_TTL || p.task.is_finished()
                            })
                            .map(|(a, _)| *a)
                            .collect();
                        for addr in stale {
                            if let Some(p) = peers.remove(&addr) {
                                p.task.abort();
                            }
                            let _ = server.disconnect(&addr).await;
                        }
                        count_bg.store(peers.len(), Ordering::Relaxed);
                    }
                    Action::None => {}
                }
            }
        });

        Ok(hub)
    }

    async fn create_session(
        &self,
        sdp_offer: String,
        target: SocketAddrV4,
        client_ip: IpAddr,
    ) -> Result<(String, String), &'static str> {
        let mut ep = self
            .endpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let sdp_stream =
            stream::once(async move { Ok::<_, std::io::Error>(sdp_offer.into_bytes()) });
        let answer_json = ep
            .session_request(sdp_stream)
            .await
            .map_err(|_| "WebRTC SDP handshake failed")?;

        let mut token = [0u8; 16];
        rand::rng().fill(&mut token);
        let hex = hex_encode(&token);
        {
            let mut g = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if g.len() > 2048 {
                let now = Instant::now();
                g.retain(|_, v| now.duration_since(v.created) <= PENDING_TTL);
            }
            g.insert(
                token,
                PendingRtc {
                    target,
                    client_ip,
                    created: Instant::now(),
                },
            );
        }
        Ok((answer_json, hex))
    }

    fn active_clients(&self) -> usize {
        self.active_count.load(Ordering::Relaxed)
    }
}

async fn spawn_rtc_udp_pipe(
    target: SocketAddrV4,
    remote: SocketAddr,
    to_rtc_tx: mpsc::Sender<(SocketAddr, Vec<u8>)>,
    lease: SlotLease,
) -> Option<ActiveRtcPeer> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    sock.connect(SocketAddr::V4(target)).await.ok()?;
    let (udp_tx, mut udp_rx) = mpsc::channel::<Vec<u8>>(256);
    let task = tokio::spawn(async move {
        let mut buf = vec![0u8; 4096];
        loop {
            tokio::select! {
                Some(pkt) = udp_rx.recv() => {
                    let _ = sock.send(&pkt).await;
                }
                res = sock.recv(&mut buf) => match res {
                    Ok(n) if n > 0 && n <= MAX_UDP_DATAGRAM => {
                        let _ = to_rtc_tx.try_send((remote, buf[..n].to_vec()));
                    }
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::WouldBlock) => {}
                    Err(_) => break,
                }
            }
        }
    });
    Some(ActiveRtcPeer {
        udp_tx,
        last_rx: Instant::now(),
        task,
        _lease: lease,
    })
}

struct AppState {
    cfg: Config,
    limiter: Arc<IpLimiter>,
    rtc: Option<Arc<RtcHub>>,
    shutdown: watch::Receiver<bool>,
}

#[derive(Deserialize)]
struct RtcReq {
    sdp: String,
    #[serde(default)]
    name: String,
}

#[tokio::main]
async fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("samp-my-relay config error: {e}");
            std::process::exit(1);
        }
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let limiter = IpLimiter::new(cfg.max_clients, cfg.max_per_ip);

    let rtc = if let (Some(listen), Some(public)) = (cfg.rtc_listen, cfg.rtc_public) {
        match RtcHub::start(listen, public, Arc::clone(&limiter), shutdown_rx.clone()).await {
            Ok(hub) => {
                eprintln!("samp-my-relay WebRTC UDP listening on {listen} (public {public})");
                Some(hub)
            }
            Err(e) => {
                eprintln!("samp-my-relay WebRTC bind failed on {listen}: {e} (continuing with /samp/udp only)");
                None
            }
        }
    } else {
        eprintln!("samp-my-relay WebRTC disabled (set SAMP_RTC_PUBLIC=<ipv4>:8791 to enable UDP DataChannel)");
        None
    };

    let listener = TcpListener::bind(cfg.listen).await.unwrap_or_else(|e| {
        eprintln!("samp-my-relay HTTP/WS bind failed on {}: {e}", cfg.listen);
        std::process::exit(1);
    });
    eprintln!(
        "samp-my-relay listening on {} -> fixed target {} (max_clients={}, origins={:?})",
        cfg.listen, cfg.fixed_target, cfg.max_clients, cfg.allowed_origins
    );

    let state = Arc::new(AppState {
        cfg,
        limiter,
        rtc,
        shutdown: shutdown_rx.clone(),
    });

    let mut sig_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let _ = wait_shutdown_signal().await;
        eprintln!("samp-my-relay shutting down gracefully...");
        let _ = shutdown_tx.send(true);
    });

    loop {
        tokio::select! {
            _ = async {
                while !*sig_shutdown.borrow() {
                    if sig_shutdown.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            } => {
                tokio::time::sleep(Duration::from_millis(250)).await;
                break;
            }
            res = listener.accept() => {
                if let Ok((stream, peer)) = res {
                    let _ = stream.set_nodelay(true);
                    let st = Arc::clone(&state);
                    tokio::spawn(async move {
                        let _ = handle_conn(stream, peer, st).await;
                    });
                }
            }
        }
    }
}

async fn wait_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).expect("SIGTERM");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn cors_headers(origin: Option<&str>, allowed: bool) -> String {
    if allowed {
        if let Some(o) = origin {
            return format!(
                "Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n"
            );
        }
    }
    String::new()
}

async fn write_http(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
}

async fn handle_conn(mut stream: TcpStream, peer: SocketAddr, state: Arc<AppState>) -> Result<(), ()> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut tmp))
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_crlfcrlf(&buf) {
            break pos;
        }
        if buf.len() > MAX_HTTP_BYTES {
            return Err(());
        }
    };

    let head_str = std::str::from_utf8(&buf[..header_end]).map_err(|_| ())?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().ok_or(())?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or(())?;
    let raw_path = parts.next().ok_or(())?;
    let path = raw_path.split('?').next().unwrap_or(raw_path);

    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let origin = headers.get("origin").map(String::as_str);
    let origin_ok = state.cfg.origin_allowed(origin);
    let cors = cors_headers(origin, origin_ok);
    let client_ip = headers
        .get("x-real-ip")
        .and_then(|s| s.parse::<IpAddr>().ok())
        .unwrap_or_else(|| peer.ip());

    if method == "OPTIONS" {
        if !origin_ok {
            write_http(&mut stream, "403 Forbidden", "text/plain", "", b"origin denied").await;
            return Ok(());
        }
        write_http(&mut stream, "204 No Content", "text/plain", &cors, b"").await;
        return Ok(());
    }

    if path == "/samp/health" && method == "GET" {
        let body = json!({
            "ok": true,
            "bridge_version": 2,
            "fixed_target": true,
            "raw_udp": true,
            "webrtc": state.rtc.is_some(),
            "clients": state.limiter.active_total(),
            "rtc_clients": state.rtc.as_ref().map(|r| r.active_clients()).unwrap_or(0),
            "max_clients": state.cfg.max_clients,
        })
        .to_string();
        write_http(&mut stream, "200 OK", "application/json", &cors, body.as_bytes()).await;
        return Ok(());
    }

    if !origin_ok {
        write_http(&mut stream, "403 Forbidden", "application/json", "", br#"{"ok":false,"error":"origin_denied"}"#).await;
        return Ok(());
    }

    if path == "/samp/rtc" && method == "POST" {
        let Some(rtc) = state.rtc.as_ref() else {
            write_http(&mut stream, "503 Service Unavailable", "application/json", &cors, br#"{"ok":false,"error":"webrtc_disabled"}"#).await;
            return Ok(());
        };
        let content_len = headers
            .get("content-length")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if content_len == 0 || content_len > MAX_HTTP_BYTES {
            write_http(&mut stream, "400 Bad Request", "application/json", &cors, br#"{"ok":false,"error":"invalid_body"}"#).await;
            return Ok(());
        }
        let body_start = header_end + 4;
        while buf.len() < body_start + content_len {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let body = &buf[body_start..body_start + content_len];
        let Ok(req) = serde_json::from_slice::<RtcReq>(body) else {
            write_http(&mut stream, "400 Bad Request", "application/json", &cors, br#"{"ok":false,"error":"bad_json"}"#).await;
            return Ok(());
        };
        let (answer_json, token) = match rtc
            .create_session(req.sdp, state.cfg.fixed_target, client_ip)
            .await
        {
            Ok(v) => v,
            Err(msg) => {
                let err = json!({"ok": false, "error": msg}).to_string();
                write_http(&mut stream, "502 Bad Gateway", "application/json", &cors, err.as_bytes()).await;
                return Ok(());
            }
        };
        let rtc_val: serde_json::Value =
            serde_json::from_str(&answer_json).unwrap_or(serde_json::Value::Null);
        let seed = gpci_seed_hex(client_ip, &req.name);
        let resp = json!({
            "ok": true,
            "ip": state.cfg.advertise_ip.to_string(),
            "port": state.cfg.fixed_target.port(),
            "gpciSeed": seed,
            "token": token,
            "rtc": rtc_val,
        })
        .to_string();
        write_http(&mut stream, "200 OK", "application/json", &cors, resp.as_bytes()).await;
        return Ok(());
    }

    if path == "/samp/udp" && method == "GET" {
        let Some(ws_key) = headers.get("sec-websocket-key") else {
            write_http(&mut stream, "400 Bad Request", "text/plain", &cors, b"missing ws key").await;
            return Ok(());
        };
        if !valid_ws_key(ws_key) {
            write_http(&mut stream, "400 Bad Request", "text/plain", &cors, b"bad ws key").await;
            return Ok(());
        }
        let Some(lease) = state.limiter.acquire(client_ip) else {
            write_http(&mut stream, "429 Too Many Requests", "text/plain", &cors, b"too many clients").await;
            return Ok(());
        };
        let accept = ws_accept_key(ws_key);
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        stream.write_all(resp.as_bytes()).await.map_err(|_| ())?;
        return serve_raw_udp_ws(stream, client_ip, state, lease).await;
    }

    write_http(&mut stream, "404 Not Found", "text/plain", &cors, b"not found").await;
    Ok(())
}

async fn serve_raw_udp_ws(
    mut stream: TcpStream,
    client_ip: IpAddr,
    state: Arc<AppState>,
    _lease: SlotLease,
) -> Result<(), ()> {
    // Expect initial JSON handshake frame `{ target, name }` (target is ignored; fixed_target is enforced).
    let first = tokio::time::timeout(Duration::from_secs(10), read_ws_frame(&mut stream))
        .await
        .map_err(|_| ())?
        .map_err(|_| ())?;
    let name = match first {
        WsFrame::Text(b) => serde_json::from_slice::<serde_json::Value>(&b)
            .ok()
            .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(String::from))
            .unwrap_or_default(),
        _ => return Err(()),
    };

    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .map_err(|_| ())?;
    sock.connect(SocketAddr::V4(state.cfg.fixed_target))
        .await
        .map_err(|_| ())?;

    let ready = json!({
        "ok": true,
        "ip": state.cfg.advertise_ip.to_string(),
        "port": state.cfg.fixed_target.port(),
        "gpciSeed": gpci_seed_hex(client_ip, &name),
    })
    .to_string();
    write_ws_frame(&mut stream, 0x1, ready.as_bytes())
        .await
        .map_err(|_| ())?;

    let mut udp_buf = [0u8; 4096];
    let mut shutdown = state.shutdown.clone();
    let mut idle = tokio::time::interval(Duration::from_secs(15));
    let mut last_rx = Instant::now();

    loop {
        tokio::select! {
            biased;
            _ = async {
                while !*shutdown.borrow() {
                    if shutdown.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            } => {
                let _ = write_ws_close(&mut stream, 1012).await;
                break;
            }
            frame = read_ws_frame(&mut stream) => {
                match frame {
                    Ok(WsFrame::Binary(pkt)) if pkt.len() <= MAX_UDP_DATAGRAM => {
                        last_rx = Instant::now();
                        let _ = sock.send(&pkt).await;
                    }
                    Ok(WsFrame::Ping(p)) => {
                        last_rx = Instant::now();
                        if write_ws_frame(&mut stream, 0xA, &p).await.is_err() {
                            break;
                        }
                    }
                    Ok(WsFrame::Pong) | Ok(WsFrame::Text(_)) => {
                        last_rx = Instant::now();
                    }
                    Ok(WsFrame::Close) | Err(_) => break,
                    Ok(WsFrame::Binary(_)) => {}
                }
            }
            res = sock.recv(&mut udp_buf) => {
                match res {
                    Ok(n) if n > 0 && n <= MAX_UDP_DATAGRAM => {
                        if write_ws_frame(&mut stream, 0x2, &udp_buf[..n]).await.is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::WouldBlock) => {}
                    Err(_) => break,
                }
            }
            _ = idle.tick() => {
                if last_rx.elapsed() > IDLE_TTL {
                    let _ = write_ws_close(&mut stream, 1000).await;
                    break;
                }
            }
        }
    }
    Ok(())
}

// ---- Minimal RFC 6455 WebSocket framing & SHA-1/Base64 (zero extra crates) ----

enum WsFrame {
    Text(Vec<u8>),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close,
}

async fn read_ws_frame(stream: &mut TcpStream) -> Result<WsFrame, ()> {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).await.map_err(|_| ())?;
    let fin = (head[0] & 0x80) != 0;
    let opcode = head[0] & 0x0f;
    let masked = (head[1] & 0x80) != 0;
    if !fin || !masked {
        return Err(());
    }
    let len_code = (head[1] & 0x7f) as u64;
    let len: usize = match len_code {
        0..=125 => len_code as usize,
        126 => {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).await.map_err(|_| ())?;
            u16::from_be_bytes(ext) as usize
        }
        _ => return Err(()),
    };
    if len > 8192 {
        return Err(());
    }
    let mut mask = [0u8; 4];
    stream.read_exact(&mut mask).await.map_err(|_| ())?;
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).await.map_err(|_| ())?;
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i & 3];
    }
    match opcode {
        0x1 => Ok(WsFrame::Text(payload)),
        0x2 => Ok(WsFrame::Binary(payload)),
        0x8 => Ok(WsFrame::Close),
        0x9 => Ok(WsFrame::Ping(payload)),
        0xA => Ok(WsFrame::Pong),
        _ => Err(()),
    }
}

async fn write_ws_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut hdr = [0u8; 4];
    hdr[0] = 0x80 | (opcode & 0x0f);
    let hlen = if payload.len() < 126 {
        hdr[1] = payload.len() as u8;
        2
    } else {
        hdr[1] = 126;
        hdr[2..4].copy_from_slice(&(payload.len() as u16).to_be_bytes());
        4
    };
    stream.write_all(&hdr[..hlen]).await?;
    stream.write_all(payload).await
}

async fn write_ws_close(stream: &mut TcpStream, code: u16) -> std::io::Result<()> {
    write_ws_frame(stream, 0x8, &code.to_be_bytes()).await
}

fn find_crlfcrlf(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == b"\r\n\r\n")
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn gpci_seed_hex(ip: IpAddr, name: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in ip.to_string().bytes().chain(b":".iter().copied()).chain(name.bytes()) {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn valid_ws_key(key: &str) -> bool {
    let b = key.as_bytes();
    b.len() == 24
        && b[22] == b'='
        && b[23] == b'='
        && b[..22]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'+' || *c == b'/')
}

fn ws_accept_key(key: &str) -> String {
    let mut buf = Vec::with_capacity(key.len() + WS_GUID.len());
    buf.extend_from_slice(key.as_bytes());
    buf.extend_from_slice(WS_GUID);
    base64_encode(&sha1(&buf))
}

fn sha1(data: &[u8]) -> [u8; 20] {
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

fn base64_encode(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for c in input.chunks(3) {
        let v = ((c[0] as u32) << 16)
            | ((c.get(1).copied().unwrap_or(0) as u32) << 8)
            | (c.get(2).copied().unwrap_or(0) as u32);
        out.push(T[((v >> 18) & 63) as usize] as char);
        out.push(T[((v >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 { T[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if c.len() > 2 { T[(v & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_vector() {
        assert_eq!(
            ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert!(valid_ws_key("dGhlIHNhbXBsZSBub25jZQ=="));
        assert!(!valid_ws_key("short"));
    }

    #[test]
    fn ip_limiter_enforces_caps() {
        let lim = IpLimiter::new(3, 2);
        let ip1: IpAddr = "1.2.3.4".parse().unwrap();
        let ip2: IpAddr = "5.6.7.8".parse().unwrap();
        let a = lim.acquire(ip1).unwrap();
        let b = lim.acquire(ip1).unwrap();
        assert!(lim.acquire(ip1).is_none());
        let c = lim.acquire(ip2).unwrap();
        assert!(lim.acquire(ip2).is_none());
        assert_eq!(lim.active_total(), 3);
        drop(a);
        assert_eq!(lim.active_total(), 2);
        drop(b);
        drop(c);
        assert_eq!(lim.active_total(), 0);
    }
}
