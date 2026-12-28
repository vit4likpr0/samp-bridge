# Security & Verification — samp-bridge

`samp-bridge` is the local **Own IP** helper for [samp.my](https://samp.my).

## Scope of operation
- Binds **exclusively** to `127.0.0.1:8789` (loopback only — unreachable from the internet or LAN).
- Does **not** require administrator privileges.
- Does **not** read user files, browser cookies, or system credentials.
- Does **not** send telemetry.
- Only accepts WebSocket connections from `https://samp.my` and forwards SA-MP game traffic directly from your IP.

## Autostart & removal (Windows)
- On first launch, `samp-bridge.exe` installs a copy at `%LOCALAPPDATA%\samp.my\samp-bridge.exe` and registers `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\SampMyBridge`.
- To completely remove autostart and stop the helper:
  ```powershell
  .\samp-bridge.exe --uninstall-autostart
  ```
