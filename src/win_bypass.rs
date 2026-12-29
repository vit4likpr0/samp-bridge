//! Windows physical Ethernet/Wi-Fi interface discovery for `samp-bridge.exe`.
//!
//! When a player has a full-tunnel VPN (such as WireGuard / OpenVPN) active with
//! a `0.0.0.0/0` metric-0 route, some game servers drop UDP packets from the VPN
//! exit IP. Binding the fallback UDP socket to a physical LAN adapter's IPv4
//! address + `IP_UNICAST_IF` routes game traffic directly over the user's ISP
//! without turning off their VPN.

use std::net::Ipv4Addr;

/// Returns `(local_ipv4, interface_index)` pairs for operational physical
/// Ethernet and Wi-Fi adapters that have an active default IPv4 route, sorted
/// by lowest route metric.
#[cfg(windows)]
pub fn physical_ipv4_adapters() -> Vec<(Ipv4Addr, u32)> {
    use std::collections::HashMap;

    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const NO_ERROR: u32 = 0;
    const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
    const IF_TYPE_IEEE80211: u32 = 71;
    const IF_OPER_STATUS_CONNECTED: u32 = 4;
    const IF_OPER_STATUS_OPERATIONAL: u32 = 5;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibIpAddrRow {
        dw_addr: u32,
        dw_index: u32,
        dw_mask: u32,
        dw_bcast_addr: u32,
        dw_reasm_size: u32,
        unused1: u16,
        w_type: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MibIpForwardRow {
        dw_forward_dest: u32,
        dw_forward_mask: u32,
        dw_forward_policy: u32,
        dw_forward_next_hop: u32,
        dw_forward_if_index: u32,
        dw_forward_type: u32,
        dw_forward_proto: u32,
        dw_forward_age: u32,
        dw_forward_next_hop_as: u32,
        dw_forward_metric1: u32,
        dw_forward_metric2: u32,
        dw_forward_metric3: u32,
        dw_forward_metric4: u32,
        dw_forward_metric5: u32,
    }

    #[repr(C)]
    struct MibIfRow {
        wsz_name: [u16; 256],
        dw_index: u32,
        dw_type: u32,
        dw_mtu: u32,
        dw_speed: u32,
        dw_phys_addr_len: u32,
        b_phys_addr: [u8; 8],
        dw_admin_status: u32,
        dw_oper_status: u32,
        dw_last_change: u32,
        dw_in_octets: u32,
        dw_in_ucast_pkts: u32,
        dw_in_nucast_pkts: u32,
        dw_in_discards: u32,
        dw_in_errors: u32,
        dw_in_unknown_protos: u32,
        dw_out_octets: u32,
        dw_out_ucast_pkts: u32,
        dw_out_nucast_pkts: u32,
        dw_out_discards: u32,
        dw_out_errors: u32,
        dw_out_qlen: u32,
        dw_descr_len: u32,
        b_descr: [u8; 256],
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIpForwardTable(p_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
        fn GetIpAddrTable(p_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
        fn GetIfEntry(p_if_row: *mut MibIfRow) -> u32;
    }

    // 1) Find interface indices with an active 0.0.0.0/0 default route, keyed by best metric.
    let mut default_route_metric: HashMap<u32, u32> = HashMap::new();
    let mut fwd_size: u32 = 0;
    let rc = unsafe { GetIpForwardTable(std::ptr::null_mut(), &mut fwd_size, 0) };
    if (rc == ERROR_INSUFFICIENT_BUFFER || rc == NO_ERROR)
        && fwd_size >= 4
        && fwd_size <= 2 * 1024 * 1024
    {
        let mut buf = vec![0u8; fwd_size as usize];
        if unsafe { GetIpForwardTable(buf.as_mut_ptr(), &mut fwd_size, 0) } == NO_ERROR {
            let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            let row_size = std::mem::size_of::<MibIpForwardRow>();
            let max_rows = buf.len().saturating_sub(4) / row_size;
            for i in 0..count.min(max_rows) {
                let row = unsafe {
                    std::ptr::read_unaligned(
                        buf.as_ptr().add(4 + i * row_size).cast::<MibIpForwardRow>(),
                    )
                };
                if row.dw_forward_dest == 0
                    && row.dw_forward_mask == 0
                    && row.dw_forward_if_index != 0
                {
                    default_route_metric
                        .entry(row.dw_forward_if_index)
                        .and_modify(|m| *m = (*m).min(row.dw_forward_metric1))
                        .or_insert(row.dw_forward_metric1);
                }
            }
        }
    }
    if default_route_metric.is_empty() {
        return Vec::new();
    }

    // 2) Enumerate IPv4 addresses and keep operational physical Ethernet/Wi-Fi NICs with a default route.
    let mut addr_size: u32 = 0;
    let rc = unsafe { GetIpAddrTable(std::ptr::null_mut(), &mut addr_size, 0) };
    if rc != ERROR_INSUFFICIENT_BUFFER && rc != NO_ERROR {
        return Vec::new();
    }
    if addr_size < 4 || addr_size > 2 * 1024 * 1024 {
        return Vec::new();
    }
    let mut addr_buf = vec![0u8; addr_size as usize];
    if unsafe { GetIpAddrTable(addr_buf.as_mut_ptr(), &mut addr_size, 0) } != NO_ERROR {
        return Vec::new();
    }
    let count = u32::from_ne_bytes([addr_buf[0], addr_buf[1], addr_buf[2], addr_buf[3]]) as usize;
    let row_size = std::mem::size_of::<MibIpAddrRow>();
    let max_rows = addr_buf.len().saturating_sub(4) / row_size;

    let mut found: Vec<(u32, Ipv4Addr, u32)> = Vec::new();
    for i in 0..count.min(max_rows) {
        let row = unsafe {
            std::ptr::read_unaligned(
                addr_buf.as_ptr().add(4 + i * row_size).cast::<MibIpAddrRow>(),
            )
        };
        let Some(&metric) = default_route_metric.get(&row.dw_index) else {
            continue;
        };
        let ip = Ipv4Addr::from(row.dw_addr.to_ne_bytes());
        if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_multicast() {
            continue;
        }
        let mut if_row: MibIfRow = unsafe { std::mem::zeroed() };
        if_row.dw_index = row.dw_index;
        if unsafe { GetIfEntry(&mut if_row) } != NO_ERROR {
            continue;
        }
        let is_phys_type =
            if_row.dw_type == IF_TYPE_ETHERNET_CSMACD || if_row.dw_type == IF_TYPE_IEEE80211;
        let is_up = if_row.dw_oper_status == IF_OPER_STATUS_OPERATIONAL
            || if_row.dw_oper_status == IF_OPER_STATUS_CONNECTED;
        if !is_phys_type || !is_up {
            continue;
        }
        let dlen = (if_row.dw_descr_len as usize).min(if_row.b_descr.len());
        let descr = String::from_utf8_lossy(&if_row.b_descr[..dlen]).to_ascii_lowercase();
        if [
            "wintun",
            "wireguard",
            "amnezia",
            "tap-",
            "tun",
            "vpn",
            "openvpn",
            "virtualbox",
            "vmware",
            "hyper-v",
            "wsl",
            "zerotier",
            "tailscale",
            "radmin",
            "hamachi",
            "vethernet",
            "loopback",
        ]
        .iter()
        .any(|needle| descr.contains(needle))
        {
            continue;
        }
        if !found
            .iter()
            .any(|&(_, existing_ip, existing_if)| existing_ip == ip && existing_if == row.dw_index)
        {
            found.push((metric, ip, row.dw_index));
        }
    }
    found.sort_by_key(|&(metric, _, if_idx)| (metric, if_idx));
    found.into_iter().map(|(_, ip, if_idx)| (ip, if_idx)).collect()
}

/// Non-Windows platforms return an empty list (standard OS routing applies).
#[cfg(not(windows))]
pub fn physical_ipv4_adapters() -> Vec<(Ipv4Addr, u32)> {
    Vec::new()
}
