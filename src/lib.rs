//! Public host shell, security boundary, and OS integration for `samp-bridge`.
//!
//! This crate publishes every part of `samp-bridge` that interacts with the
//! user's operating system, loopback HTTP/WebSocket server, CORS/Origin checks,
//! target address filtering, autostart registration, and Windows physical
//! adapter discovery.
//!
//! The proprietary game-protocol transport engine is linked separately in
//! official release builds through the [`SessionBackend`] trait boundary.

pub mod autostart;
pub mod security;
pub mod win_bypass;
pub mod ws;

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

/// Default loopback port used by `samp.my` to reach the local bridge.
pub const DEFAULT_PORT: u16 = 8789;

/// Configuration for the local loopback bridge server.
#[derive(Clone, Debug)]
pub struct BridgeConfig {
    /// Loopback bind address (always `127.0.0.1:<port>`).
    pub bind: SocketAddr,
    /// Optional additional allowed `Origin` headers beyond `https://samp.my`
    /// and local loopback origins.
    pub allowed_origins: Vec<String>,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT)),
            allowed_origins: Vec::new(),
        }
    }
}

/// Abstract boundary between the auditable local WebSocket host shell and the
/// closed-source game-protocol transport engine used in official releases.
pub trait SessionBackend: Send + Sync + 'static {
    /// Human-readable backend status reported on `GET /samp/health`.
    fn mode_label(&self) -> &'static str;

    /// Handles an authenticated WebSocket session after the loopback `Origin`,
    /// `Upgrade`, and RFC 6455 handshake checks have succeeded.
    ///
    /// Implementations must validate any requested remote endpoint through
    /// [`security::resolve_public_endpoint`] before opening outbound UDP sockets.
    fn handle_session(&self, conn: ws::WsConnection, target_guard: fn(&str) -> Result<SocketAddrV4, &'static str>);
}

/// Default placeholder backend compiled into the public audit repository.
///
/// Official binaries distributed at `https://samp.my/dl/` link the private
/// game-protocol transport implementation in place of this stub.
pub struct AuditStubBackend;

impl SessionBackend for AuditStubBackend {
    fn mode_label(&self) -> &'static str {
        "public-audit-shell"
    }

    fn handle_session(
        &self,
        mut conn: ws::WsConnection,
        _target_guard: fn(&str) -> Result<SocketAddrV4, &'static str>,
    ) {
        let notice = r#"{"type":"error","reason":"This build only includes the public samp-bridge host shell. Official binaries with the private protocol core are distributed at https://samp.my/dl/."}"#;
        let _ = conn.send_text(notice.as_bytes());
        let _ = conn.send_close();
    }
}
