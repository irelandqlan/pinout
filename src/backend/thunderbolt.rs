use crate::backend::model::ThunderboltDevice;
use crate::backend::sysfs::{collect_raw_sysfs, read_attr, read_u32};
use std::fs;
use std::path::Path;

const THUNDERBOLT_ROOT: &str = "/sys/bus/thunderbolt/devices";

pub fn scan_thunderbolt_devices() -> Vec<ThunderboltDevice> {
    scan_thunderbolt_devices_from(Path::new(THUNDERBOLT_ROOT))
}

pub fn scan_thunderbolt_devices_from(root: &Path) -> Vec<ThunderboltDevice> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };

    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let sys_name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        // Skip retimer/xdomain service subnodes unless they have generation or security
        let is_domain = sys_name.starts_with("domain");
        let generation = read_u32(&path, "generation");
        let security_level = read_attr(&path, "security");
        if !is_domain && generation.is_none() && read_attr(&path, "unique_id").is_none() {
            continue;
        }

        devices.push(ThunderboltDevice {
            sys_name,
            sysfs_path: path.to_string_lossy().to_string(),
            is_domain,
            vendor_name: read_attr(&path, "vendor_name"),
            device_name: read_attr(&path, "device_name"),
            vendor_id: read_attr(&path, "vendor"),
            device_id: read_attr(&path, "device"),
            generation,
            rx_speed: read_attr(&path, "rx_speed"),
            rx_lanes: read_u32(&path, "rx_lanes"),
            tx_speed: read_attr(&path, "tx_speed"),
            tx_lanes: read_u32(&path, "tx_lanes"),
            authorized: read_attr(&path, "authorized"),
            security_level,
            nvm_version: read_attr(&path, "nvm_version"),
            unique_id: read_attr(&path, "unique_id"),
            raw_sysfs: collect_raw_sysfs(&path),
        });
    }

    devices.sort_by(|a, b| a.sys_name.cmp(&b.sys_name));
    devices
}
