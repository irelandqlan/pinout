use crate::backend::hwids::HwIds;
use crate::backend::model::ThunderboltDevice;
use crate::backend::sysfs::{collect_raw_sysfs, read_attr, read_symlink_basename, read_u32};
use std::fs;
use std::path::Path;

const THUNDERBOLT_ROOT: &str = "/sys/bus/thunderbolt/devices";
const PCI_ROOT: &str = "/sys/bus/pci/devices";

pub fn scan_thunderbolt_devices() -> Vec<ThunderboltDevice> {
    scan_thunderbolt_devices_from(Path::new(THUNDERBOLT_ROOT), Path::new(PCI_ROOT))
}

pub fn scan_thunderbolt_devices_from(tb_root: &Path, pci_root: &Path) -> Vec<ThunderboltDevice> {
    let mut devices = Vec::new();
    let mut seen_tb_sysfs = false;

    if let Ok(entries) = fs::read_dir(tb_root) {
        for entry in entries.flatten() {
            let sys_name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let is_domain = sys_name.starts_with("domain");
            let generation = read_u32(&path, "generation");
            let security_level = read_attr(&path, "security");
            let unique_id = read_attr(&path, "unique_id");
            let rx_speed = read_attr(&path, "rx_speed");
            let tx_speed = read_attr(&path, "tx_speed");

            // Keep domains, host/downstream routers, and any node with link/id metadata
            if !is_domain
                && generation.is_none()
                && unique_id.is_none()
                && rx_speed.is_none()
                && tx_speed.is_none()
            {
                continue;
            }

            let vendor_name = read_attr(&path, "vendor_name");
            let device_name = read_attr(&path, "device_name").or_else(|| {
                if is_domain {
                    Some(format!("Thunderbolt / USB4 Domain ({sys_name})"))
                } else if sys_name.ends_with("-0") {
                    Some("Host Router".to_string())
                } else {
                    None
                }
            });

            seen_tb_sysfs = true;
            devices.push(ThunderboltDevice {
                sys_name,
                sysfs_path: path.to_string_lossy().to_string(),
                is_domain,
                vendor_name,
                device_name,
                vendor_id: read_attr(&path, "vendor"),
                device_id: read_attr(&path, "device"),
                generation,
                rx_speed,
                rx_lanes: read_u32(&path, "rx_lanes"),
                tx_speed,
                tx_lanes: read_u32(&path, "tx_lanes"),
                authorized: read_attr(&path, "authorized"),
                security_level,
                nvm_version: read_attr(&path, "nvm_version"),
                unique_id,
                raw_sysfs: collect_raw_sysfs(&path),
            });
        }
    }

    // Fallback / supplement: detect Thunderbolt / USB4 NHI host controllers directly on PCI
    // (PCI class 0x0c0340 = USB4/TB Host Interface, or any device bound to the `thunderbolt` driver).
    // This catches Thunderbolt controllers even when `/sys/bus/thunderbolt` is hidden, empty, or suspended.
    if let Ok(entries) = fs::read_dir(pci_root) {
        let ids = HwIds::global();
        for entry in entries.flatten() {
            let pci_addr = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let cls = read_attr(&path, "class").unwrap_or_default();
            let driver = read_symlink_basename(&path.join("driver"));
            let is_tb_pci =
                cls.starts_with("0x0c0340") || driver.as_deref() == Some("thunderbolt");
            if !is_tb_pci {
                continue;
            }

            // Avoid duplicating a host controller if we already got rich entries from /sys/bus/thunderbolt
            // unless it's clearly a separate PCI controller not represented by any domain/router.
            if seen_tb_sysfs {
                let already_present = devices.iter().any(|d| d.sysfs_path.contains(&pci_addr));
                if already_present {
                    continue;
                }
            }

            let vendor_id = read_attr(&path, "vendor");
            let device_id = read_attr(&path, "device");
            let vendor_name = vendor_id
                .as_deref()
                .and_then(|v| ids.pci_vendor(v))
                .map(String::from);
            let device_name = match (vendor_id.as_deref(), device_id.as_deref()) {
                (Some(v), Some(d)) => ids.pci_device(v, d).map(String::from),
                _ => None,
            }
            .or_else(|| Some("Thunderbolt / USB4 Host Controller".to_string()));

            let power_state = read_attr(&path, "power_state");
            let mut raw = collect_raw_sysfs(&path);
            if let Some(drv) = &driver {
                raw.insert("driver".to_string(), drv.clone());
            }
            if let Some(ps) = &power_state {
                raw.insert("power_state".to_string(), ps.clone());
            }

            devices.push(ThunderboltDevice {
                sys_name: pci_addr,
                sysfs_path: path.to_string_lossy().to_string(),
                is_domain: true,
                vendor_name,
                device_name,
                vendor_id,
                device_id,
                generation: if cls.starts_with("0x0c0340") {
                    Some(4)
                } else {
                    None
                },
                rx_speed: None,
                rx_lanes: None,
                tx_speed: None,
                tx_lanes: None,
                authorized: None,
                security_level: power_state.map(|s| format!("PCI Power State: {s}")),
                nvm_version: None,
                unique_id: None,
                raw_sysfs: raw,
            });
        }
    }

    devices.sort_by(|a, b| a.sys_name.cmp(&b.sys_name));
    devices
}
