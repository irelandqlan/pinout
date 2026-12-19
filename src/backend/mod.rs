pub mod demo;
pub mod diagnostics;
pub mod display;
pub mod export;
pub mod hwids;
pub mod model;
pub mod monitor;
pub mod ports;
pub mod store;
pub mod sysfs;
#[cfg(test)]
mod tests;
pub mod thunderbolt;
pub mod typec;
pub mod usb;

use chrono::Local;
use model::SystemSnapshot;
use monitor::ScanMask;

/// Capture a fresh, complete snapshot of all USB, USB-C, Thunderbolt, Display, Network,
/// Audio jack, SATA, and NVMe ports, hydrated with persisted custom port nicknames and verified speeds.
pub fn scan_system() -> SystemSnapshot {
    let mut port_store = store::PortStore::load();
    scan_system_with_store(&mut port_store)
}

/// Same as [`scan_system`], reusing an already-loaded [`store::PortStore`] to avoid
/// re-reading and parsing `ports.json` on every rescan.
pub fn scan_system_with_store(port_store: &mut store::PortStore) -> SystemSnapshot {
    let mut snapshot = SystemSnapshot {
        captured_at: Local::now(),
        usb_controllers: usb::scan_usb_controllers(),
        typec_ports: typec::scan_typec_ports(),
        thunderbolt_devices: thunderbolt::scan_thunderbolt_devices(),
        display_ports: display::scan_display_ports(),
        network_ports: ports::scan_network_ports(),
        audio_jacks: ports::scan_audio_jacks(),
        sata_ports: ports::scan_sata_ports(),
        nvme_slots: ports::scan_nvme_slots(),
        diagnostics: Vec::new(),
    };
    port_store.apply_and_record(&mut snapshot);
    snapshot.diagnostics = diagnostics::analyze_snapshot(&snapshot);
    snapshot
}

/// Incrementally rescan only the subsystems selected by `mask`, reusing unchanged data from `prev`.
pub fn rescan_snapshot(
    prev: &SystemSnapshot,
    mask: ScanMask,
    port_store: &mut store::PortStore,
) -> SystemSnapshot {
    if mask == ScanMask::ALL {
        return scan_system_with_store(port_store);
    }

    let mut snapshot = SystemSnapshot {
        captured_at: Local::now(),
        usb_controllers: if mask.has_usb() {
            usb::scan_usb_controllers()
        } else {
            prev.usb_controllers.clone()
        },
        typec_ports: if mask.has_usb() {
            typec::scan_typec_ports()
        } else {
            prev.typec_ports.clone()
        },
        thunderbolt_devices: if mask.has_usb() {
            thunderbolt::scan_thunderbolt_devices()
        } else {
            prev.thunderbolt_devices.clone()
        },
        display_ports: if mask.has_display() {
            display::scan_display_ports()
        } else {
            prev.display_ports.clone()
        },
        network_ports: if mask.has_ports() {
            ports::scan_network_ports()
        } else {
            prev.network_ports.clone()
        },
        audio_jacks: if mask.has_ports() {
            ports::scan_audio_jacks()
        } else {
            prev.audio_jacks.clone()
        },
        sata_ports: if mask.has_ports() {
            ports::scan_sata_ports()
        } else {
            prev.sata_ports.clone()
        },
        nvme_slots: if mask.has_ports() {
            ports::scan_nvme_slots()
        } else {
            prev.nvme_slots.clone()
        },
        diagnostics: Vec::new(),
    };
    if mask.has_usb() {
        port_store.apply_and_record(&mut snapshot);
    }
    snapshot.diagnostics = diagnostics::analyze_snapshot(&snapshot);
    snapshot
}
