//! Cross-platform user-level autostart registration, removal, and single-instance
//! cleanup for `samp-bridge`.
//!
//! Never requests administrator privileges:
//! - Windows: copies to `%LOCALAPPDATA%\samp.my\samp-bridge.exe` and writes
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\SampMyBridge`
//! - Linux: writes `$XDG_CONFIG_HOME/autostart/samp-my-bridge.desktop`
//! - macOS: writes `~/Library/LaunchAgents/my.samp.bridge.plist`

use std::io;

/// Returns `true` if the executable name starts with `samp-bridge` (e.g.
/// `samp-bridge.exe` or `samp-bridge (1).exe`).
pub fn is_bridge_binary_name() -> bool {
    std::env::args()
        .next()
        .and_then(|p| {
            std::path::Path::new(&p)
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
        })
        .is_some_and(|stem| stem.starts_with("samp-bridge"))
}

/// Terminates older `samp-bridge*.exe` instances on Windows so upgrades never
/// remain bound to an outdated process.
#[cfg(windows)]
pub fn kill_other_bridge_instances() -> bool {
    use std::os::windows::process::CommandExt;
    use std::time::Duration;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let my_pid = std::process::id();
    let mut killed = false;
    if let Ok(out) = std::process::Command::new("tasklist.exe")
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .stderr(std::process::Stdio::null())
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let mut cols = line.split("\",\"");
            let Some(raw_name) = cols.next() else { continue };
            let Some(raw_pid) = cols.next() else { continue };
            let name = raw_name.trim_matches('"').to_ascii_lowercase();
            if !name.starts_with("samp-bridge") {
                continue;
            }
            let Ok(pid) = raw_pid.trim_matches('"').parse::<u32>() else { continue };
            if pid == my_pid {
                continue;
            }
            let _ = std::process::Command::new("taskkill.exe")
                .args(["/F", "/PID", &pid.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            killed = true;
        }
    }
    if killed {
        std::thread::sleep(Duration::from_millis(400));
    }
    killed
}

#[cfg(not(windows))]
pub fn kill_other_bridge_instances() -> bool {
    false
}

/// Registers the current binary for per-user autostart on login.
#[cfg(windows)]
pub fn install_bridge_autostart() -> io::Result<String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let current = std::env::current_exe()?;
    let target = if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let dir = std::path::PathBuf::from(local_app).join("samp.my");
        let _ = std::fs::create_dir_all(&dir);
        let dst = dir.join("samp-bridge.exe");
        let same = current
            .canonicalize()
            .ok()
            .zip(dst.canonicalize().ok())
            .is_some_and(|(a, b)| a == b);
        if !same {
            kill_other_bridge_instances();
            let needs_replace = match (std::fs::metadata(&current), std::fs::metadata(&dst)) {
                (Ok(a), Ok(b)) => {
                    a.len() != b.len()
                        || std::fs::read(&current).ok() != std::fs::read(&dst).ok()
                }
                (_, Err(_)) => true,
                _ => false,
            };
            if needs_replace {
                let _ = std::fs::copy(&current, &dst);
            }
        }
        if dst.exists() { dst } else { current }
    } else {
        current
    };
    let cmd_value = format!("\"{}\" --local-bridge", target.display());
    let status = std::process::Command::new("reg.exe")
        .args([
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "SampMyBridge",
            "/t",
            "REG_SZ",
            "/d",
            &cmd_value,
            "/f",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "reg.exe returned non-zero status",
        ));
    }
    Ok(target.display().to_string())
}

/// Removes the per-user Windows autostart registry entry.
#[cfg(windows)]
pub fn uninstall_bridge_autostart() -> io::Result<()> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("reg.exe")
        .args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "SampMyBridge",
            "/f",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    Ok(())
}

/// Registers the current binary as an XDG autostart desktop entry on Linux.
#[cfg(target_os = "linux")]
pub fn install_bridge_autostart() -> io::Result<String> {
    let current = std::env::current_exe()?;
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "HOME not set"))?;
    let dir = base.join("autostart");
    std::fs::create_dir_all(&dir)?;
    let desktop = dir.join("samp-my-bridge.desktop");
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=samp.my Local Bridge\nExec=\"{}\" --local-bridge\nHidden=false\nNoDisplay=false\nX-GNOME-Autostart-enabled=true\n",
        current.display()
    );
    std::fs::write(&desktop, content)?;
    Ok(desktop.display().to_string())
}

/// Removes the XDG autostart desktop entry on Linux.
#[cfg(target_os = "linux")]
pub fn uninstall_bridge_autostart() -> io::Result<()> {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "HOME not set"))?;
    let _ = std::fs::remove_file(base.join("autostart").join("samp-my-bridge.desktop"));
    Ok(())
}

/// Registers a per-user LaunchAgent plist on macOS.
#[cfg(target_os = "macos")]
pub fn install_bridge_autostart() -> io::Result<String> {
    let current = std::env::current_exe()?;
    let home = std::env::var("HOME")
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "HOME not set"))?;
    let dir = std::path::PathBuf::from(home).join("Library/LaunchAgents");
    std::fs::create_dir_all(&dir)?;
    let plist = dir.join("my.samp.bridge.plist");
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>my.samp.bridge</string>\n<key>ProgramArguments</key><array><string>{}</string><string>--local-bridge</string></array>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n",
        current.display()
    );
    std::fs::write(&plist, content)?;
    Ok(plist.display().to_string())
}

/// Removes the per-user LaunchAgent plist on macOS.
#[cfg(target_os = "macos")]
pub fn uninstall_bridge_autostart() -> io::Result<()> {
    let home = std::env::var("HOME")
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "HOME not set"))?;
    let _ = std::fs::remove_file(
        std::path::PathBuf::from(home).join("Library/LaunchAgents/my.samp.bridge.plist"),
    );
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn install_bridge_autostart() -> io::Result<String> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported OS"))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn uninstall_bridge_autostart() -> io::Result<()> {
    Ok(())
}
