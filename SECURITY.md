# Security & Verification — samp-bridge

`samp-bridge` is the local **Own IP** helper for [samp.my](https://samp.my).

## Architecture boundary
- **Publicly auditable (this repository):**
  - Loopback-only HTTP/WebSocket host (`src/ws.rs`)
  - Origin, DNS-rebinding, and public-IPv4 target guards (`src/security.rs`)
  - User-level autostart installation and removal (`src/autostart.rs`)
  - Windows physical NIC discovery for VPN bypass (`src/win_bypass.rs`)
- **Closed-source (linked in official releases):**
  - Proprietary game-protocol transport engine implementing `SessionBackend` (`src/lib.rs`)

## Scope of operation
- Binds **exclusively** to `127.0.0.1:8789` (loopback only — unreachable from the internet or LAN).
- Rejects non-loopback `Host` headers (anti-DNS-rebinding) and foreign `Origin` headers.
- Blocks all non-public IPv4 targets (RFC 1918 LAN, loopback, link-local, CGNAT, multicast, `.local`/`.lan`).
- Does **not** require administrator privileges.
- Does **not** read user files, browser cookies, or system credentials.
- Does **not** send telemetry.
- **Zero password / traffic interception:** in Own IP mode (`samp-bridge`) or via a server-hosted [`relay-docker`](relay-docker/README.md) container, all SA-MP UDP traffic (passwords, 2FA codes, dialogs, chat) travels directly between the player and the game server — never through `samp.my` servers. In the default browser mode, RakNet/SA-MP runs locally inside `samp_proto.wasm` over WebRTC UDP (`/samp/rtc`) / stateless `/samp/udp`. See [PRIVACY.md](PRIVACY.md) for full details.

## Autostart & removal (Windows)
- On first launch, `samp-bridge.exe` installs a copy at `%LOCALAPPDATA%\samp.my\samp-bridge.exe` and registers `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\SampMyBridge`.
- To completely remove autostart and stop the helper:
  ```powershell
  .\samp-bridge.exe --uninstall-autostart
  ```
