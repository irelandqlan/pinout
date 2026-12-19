use crate::backend::model::{EventKind, HotplugEvent, SystemSnapshot, UsbDevice};
use chrono::Local;
use std::collections::BTreeMap;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// Bitmask of hardware subsystems that need rescanning after a kernel uevent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanMask(u8);

impl ScanMask {
    pub const EMPTY: Self = Self(0);
    pub const USB: Self = Self(1 << 0);
    pub const DISPLAY: Self = Self(1 << 1);
    pub const PORTS: Self = Self(1 << 2);
    pub const ALL: Self = Self(Self::USB.0 | Self::DISPLAY.0 | Self::PORTS.0);

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn has_usb(self) -> bool {
        (self.0 & Self::USB.0) != 0
    }

    pub const fn has_display(self) -> bool {
        (self.0 & Self::DISPLAY.0) != 0
    }

    pub const fn has_ports(self) -> bool {
        (self.0 & Self::PORTS.0) != 0
    }
}

fn subsystem_to_mask(sub: &str) -> ScanMask {
    match sub {
        "usb" | "typec" | "thunderbolt" | "power_supply" => ScanMask::USB,
        "drm" => ScanMask::DISPLAY,
        "net" | "sound" => ScanMask::PORTS,
        _ => ScanMask::EMPTY,
    }
}

/// Open a non-blocking Linux `NETLINK_KOBJECT_UEVENT` socket for zero-thread,
/// event-driven hotplug monitoring directly on the GLib main loop.
pub fn open_uevent_socket() -> Option<OwnedFd> {
    let sock = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if sock < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(sock) };

    let mut addr: libc::sockaddr_nl = unsafe { mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as u16;
    addr.nl_pid = 0; // kernel assigns pid
    addr.nl_groups = 1; // kernel uevents

    let bind_res = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            &addr as *const libc::sockaddr_nl as *const libc::sockaddr,
            mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if bind_res < 0 {
        return None;
    }

    Some(fd)
}

/// Drain all pending uevent datagrams from a non-blocking netlink socket and return
/// the union of hardware subsystems that emitted events.
pub fn drain_relevant_uevents(fd: &OwnedFd) -> ScanMask {
    let mut buf = [0u8; 4096];
    let mut mask = ScanMask::EMPTY;

    loop {
        let n = unsafe {
            libc::recv(
                fd.as_raw_fd(),
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
                0,
            )
        };
        if n <= 0 {
            break;
        }
        if mask == ScanMask::ALL {
            // Keep draining the socket buffer so we don't spin on stale events.
            continue;
        }
        let slice = &buf[..n as usize];
        for part in slice.split(|&b| b == 0) {
            if let Ok(s) = std::str::from_utf8(part)
                && let Some(sub) = s.strip_prefix("SUBSYSTEM=")
            {
                mask = mask.union(subsystem_to_mask(sub));
                break;
            }
        }
    }

    mask
}

/// Diff two `SystemSnapshot`s to generate human-readable `HotplugEvent` entries.
pub fn diff_snapshots(prev: &SystemSnapshot, next: &SystemSnapshot) -> Vec<HotplugEvent> {
    let mut events = Vec::new();
    let now = Local::now();

    // 1. Diff USB devices
    let mut prev_usb = BTreeMap::new();
    let mut next_usb = BTreeMap::new();
    for c in &prev.usb_controllers {
        for h in &c.root_hubs {
            collect_usb_map(h, &mut prev_usb);
        }
    }
    for c in &next.usb_controllers {
        for h in &c.root_hubs {
            collect_usb_map(h, &mut next_usb);
        }
    }

    for (id, dev) in &next_usb {
        if !prev_usb.contains_key(id) {
            events.push(HotplugEvent {
                timestamp: now,
                subsystem: "USB".to_string(),
                kind: EventKind::Connected,
                target_id: (*id).to_string(),
                summary: format!("{} connected", dev.display_name()),
                details: format!(
                    "Bus {} Dev {} • {} • {}",
                    dev.bus_num,
                    dev.dev_num,
                    dev.speed_label,
                    dev.max_power_ma
                        .map(|m| format!("{m} mA"))
                        .unwrap_or_else(|| "0 mA".to_string())
                ),
            });
        }
    }
    for (id, dev) in &prev_usb {
        if !next_usb.contains_key(id) {
            events.push(HotplugEvent {
                timestamp: now,
                subsystem: "USB".to_string(),
                kind: EventKind::Disconnected,
                target_id: (*id).to_string(),
                summary: format!("{} disconnected", dev.display_name()),
                details: format!("Was at {} ({}:{})", dev.sys_name, dev.vendor_id, dev.product_id),
            });
        }
    }

    // 2. Diff Display ports
    let prev_disp: BTreeMap<&str, _> = prev.display_ports.iter().map(|d| (d.id.as_str(), d)).collect();
    for d in &next.display_ports {
        if let Some(old) = prev_disp.get(d.id.as_str()) {
            if !old.connected && d.connected {
                let monitor = d
                    .edid
                    .as_ref()
                    .and_then(|e| e.model_name.as_deref())
                    .unwrap_or("Monitor");
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "Display".to_string(),
                    kind: EventKind::Connected,
                    target_id: d.id.clone(),
                    summary: format!("{monitor} connected on {}", d.connector_name),
                    details: d
                        .modes
                        .first()
                        .map(|m| format!("Preferred/Top mode: {m}"))
                        .unwrap_or_else(|| d.connector_type.clone()),
                });
            } else if old.connected && !d.connected {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "Display".to_string(),
                    kind: EventKind::Disconnected,
                    target_id: d.id.clone(),
                    summary: format!("Display disconnected from {}", d.connector_name),
                    details: d.connector_type.clone(),
                });
            }
        }
    }

    // 3. Diff USB-C partners
    let prev_tc: BTreeMap<&str, _> = prev.typec_ports.iter().map(|p| (p.name.as_str(), p)).collect();
    for p in &next.typec_ports {
        if let Some(old) = prev_tc.get(p.name.as_str()) {
            if old.partner.is_none() && p.partner.is_some() {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "USB-C".to_string(),
                    kind: EventKind::Connected,
                    target_id: p.name.clone(),
                    summary: format!("USB-C partner connected on {}", p.name),
                    details: format!(
                        "Power: {} • Data: {}",
                        p.power_role.as_deref().unwrap_or("?"),
                        p.data_role.as_deref().unwrap_or("?")
                    ),
                });
            } else if old.partner.is_some() && p.partner.is_none() {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "USB-C".to_string(),
                    kind: EventKind::Disconnected,
                    target_id: p.name.clone(),
                    summary: format!("USB-C partner disconnected from {}", p.name),
                    details: "Port is now empty".to_string(),
                });
            }
        }
    }

    // 4. Diff Network carrier changes
    let prev_net: BTreeMap<&str, _> = prev
        .network_ports
        .iter()
        .map(|n| (n.interface_name.as_str(), n))
        .collect();
    for n in &next.network_ports {
        if let Some(old) = prev_net.get(n.interface_name.as_str()) {
            if !old.connected && n.connected {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "Network".to_string(),
                    kind: EventKind::Connected,
                    target_id: n.interface_name.clone(),
                    summary: format!("{} connected", n.interface_name),
                    details: n
                        .speed_mbps
                        .map(|s| format!("{} • {s} Mbps", n.kind_label))
                        .unwrap_or_else(|| n.kind_label.clone()),
                });
            } else if old.connected && !n.connected {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "Network".to_string(),
                    kind: EventKind::Disconnected,
                    target_id: n.interface_name.clone(),
                    summary: format!("{} disconnected", n.interface_name),
                    details: n.kind_label.clone(),
                });
            }
        }
    }

    // 5. Diff Audio Jack plug-in state
    let prev_jacks: BTreeMap<(u32, &str), _> = prev
        .audio_jacks
        .iter()
        .map(|j| ((j.card_index, j.node_id.as_str()), j))
        .collect();
    for j in &next.audio_jacks {
        if j.phantom {
            continue;
        }
        if let Some(old) = prev_jacks.get(&(j.card_index, j.node_id.as_str())) {
            if old.plugged_in != Some(true) && j.plugged_in == Some(true) {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "Audio".to_string(),
                    kind: EventKind::Connected,
                    target_id: format!("card{}:{}", j.card_index, j.node_id),
                    summary: format!("{} plugged in", j.label),
                    details: format!("{} • {}", j.location, j.connector),
                });
            } else if old.plugged_in == Some(true) && j.plugged_in == Some(false) {
                events.push(HotplugEvent {
                    timestamp: now,
                    subsystem: "Audio".to_string(),
                    kind: EventKind::Disconnected,
                    target_id: format!("card{}:{}", j.card_index, j.node_id),
                    summary: format!("{} unplugged", j.label),
                    details: format!("{} • {}", j.location, j.connector),
                });
            }
        }
    }

    events
}

fn collect_usb_map<'a>(dev: &'a UsbDevice, map: &mut BTreeMap<&'a str, &'a UsbDevice>) {
    if !dev.is_root_hub {
        map.insert(dev.sys_name.as_str(), dev);
    }
    for port in &dev.ports {
        if let Some(child) = &port.device {
            collect_usb_map(child, map);
        }
    }
}
