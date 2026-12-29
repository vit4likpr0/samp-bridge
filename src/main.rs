//! Entry point for the public auditable `samp-bridge` host shell.

use samp_bridge::autostart::{
    install_bridge_autostart, is_bridge_binary_name, kill_other_bridge_instances,
    uninstall_bridge_autostart,
};
use samp_bridge::{ws, AuditStubBackend, BridgeConfig, DEFAULT_PORT};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

fn print_help() {
    eprintln!(
        "samp-bridge — local Own IP host shell for https://samp.my\n\
         \n\
         Usage:\n\
         \tsamp-bridge [--local-bridge] [--port <port>] [--no-autostart]\n\
         \tsamp-bridge --uninstall-autostart\n\
         \n\
         Options:\n\
         \t--local-bridge         Run local loopback WebSocket host (default for samp-bridge binary)\n\
         \t--port <port>          Loopback port on 127.0.0.1 (default: {DEFAULT_PORT})\n\
         \t--no-autostart         Skip registering per-user login autostart\n\
         \t--uninstall-autostart  Remove autostart entry, stop running instances, and exit\n\
         \t-h, --help             Show this help text"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return;
    }

    if args.iter().any(|a| a == "--uninstall-autostart") {
        let _ = kill_other_bridge_instances();
        match uninstall_bridge_autostart() {
            Ok(()) => eprintln!("samp.my Local Bridge: autostart removed."),
            Err(err) => {
                eprintln!("samp.my Local Bridge: failed to remove autostart: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    let mut port = DEFAULT_PORT;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--port" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("--port requires a numeric argument");
                std::process::exit(2);
            };
            port = val.parse::<u16>().unwrap_or_else(|_| {
                eprintln!("invalid --port value: {val}");
                std::process::exit(2);
            });
            if port == 0 {
                eprintln!("--port must be non-zero");
                std::process::exit(2);
            }
            i += 2;
            continue;
        }
        i += 1;
    }

    let register_autostart = (args.iter().any(|a| a == "--local-bridge") || is_bridge_binary_name())
        && !args.iter().any(|a| a == "--no-autostart");
    if register_autostart {
        match install_bridge_autostart() {
            Ok(path) => eprintln!("samp.my Local Bridge: autostart enabled ({path})"),
            Err(err) => eprintln!("samp.my Local Bridge: autostart skipped ({err})"),
        }
    }

    let config = BridgeConfig {
        bind: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        allowed_origins: Vec::new(),
    };

    let backend = Arc::new(AuditStubBackend);
    if let Err(err) = ws::serve_loopback(config, backend) {
        eprintln!("samp.my Local Bridge stopped: {err}");
        std::process::exit(1);
    }
}
