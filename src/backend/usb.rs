use crate::backend::hwids::{HwIds, format_vendor_device, usb_class_name};
use crate::backend::model::{
    PhysicalLocation, PhysicalUsbPort, SpeedTier, UsbController, UsbDevice, UsbEndpoint,
    UsbInterface, UsbPort, plural,
};
use crate::backend::sysfs::{
    collect_raw_sysfs, read_attr, read_hex_u16, read_hex_u8, read_symlink_basename, read_u32,
    read_u64,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const USB_DEVICES_ROOT: &str = "/sys/bus/usb/devices";

pub fn scan_usb_controllers() -> Vec<UsbController> {
    scan_usb_controllers_from(Path::new(USB_DEVICES_ROOT))
}

pub fn scan_usb_controllers_from(usb_root: &Path) -> Vec<UsbController> {
    let Ok(entries) = fs::read_dir(usb_root) else {
        return Vec::new();
    };

    let mut root_hubs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("usb") && name[3..].chars().all(|c| c.is_ascii_digit()) {
            let path = fs::canonicalize(entry.path()).unwrap_or_else(|_| entry.path());
            root_hubs.push((name, path));
        }
    }

    root_hubs.sort_by_key(|(name, _)| name[3..].parse::<u32>().unwrap_or(u32::MAX));

    let mut by_controller: BTreeMap<String, UsbController> = BTreeMap::new();

    for (hub_name, hub_path) in root_hubs {
        let parent_path = hub_path.parent().map(Path::to_path_buf);
        let (ctrl_key, ctrl_meta) = match parent_path {
            Some(ref p) => read_controller_info(p),
            None => (
                format!("unknown-{hub_name}"),
                ControllerMeta {
                    pci_address: "Virtual / Platform".to_string(),
                    name: "USB Host Controller".to_string(),
                    vendor_name: None,
                    device_name: None,
                    driver: None,
                    controller_type: "USB".to_string(),
                },
            ),
        };

        if let Some(hub_dev) = read_usb_device(&hub_path, &hub_name, true) {
            let entry = by_controller.entry(ctrl_key).or_insert_with(|| UsbController {
                pci_address: ctrl_meta.pci_address,
                name: ctrl_meta.name,
                vendor_name: ctrl_meta.vendor_name,
                device_name: ctrl_meta.device_name,
                driver: ctrl_meta.driver,
                controller_type: ctrl_meta.controller_type,
                root_hubs: Vec::new(),
                physical_ports: Vec::new(),
            });
            entry.root_hubs.push(hub_dev);
        }
    }

    let mut controllers: Vec<UsbController> = by_controller.into_values().collect();
    for ctrl in &mut controllers {
        ctrl.physical_ports = build_physical_ports(&ctrl.pci_address, &ctrl.root_hubs);
    }
    controllers
}

/// Merge paired USB 2.0 and USB 3.x logical root-hub ports (via sysfs `peer`) into unified physical sockets.
fn build_physical_ports(pci_address: &str, root_hubs: &[UsbDevice]) -> Vec<PhysicalUsbPort> {
    let mut all_ports: Vec<&UsbPort> = Vec::new();
    for hub in root_hubs {
        for p in &hub.ports {
            all_ports.push(p);
        }
    }

    let by_id: HashMap<&str, &UsbPort> = all_ports.iter().map(|p| (p.id.as_str(), *p)).collect();
    let mut visited: HashSet<&str> = HashSet::new();
    let mut result = Vec::new();

    // Process higher-speed ports first so primary IDs prefer USB 3.x when paired
    let mut ordered = all_ports.clone();
    ordered.sort_by(|a, b| {
        b.hub_speed_mbps
            .unwrap_or(0)
            .cmp(&a.hub_speed_mbps.unwrap_or(0))
            .then(a.port_number.cmp(&b.port_number))
    });

    for p in ordered {
        if visited.contains(p.id.as_str()) {
            continue;
        }
        visited.insert(p.id.as_str());

        let peer = p
            .peer_port
            .as_deref()
            .and_then(|pid| by_id.get(pid).copied())
            .filter(|peer_p| !visited.contains(peer_p.id.as_str()));

        if let Some(peer_p) = peer {
            visited.insert(peer_p.id.as_str());
        }

        let (p_hi, p_lo) = match peer {
            Some(peer_p)
                if peer_p.hub_speed_mbps.unwrap_or(0) > p.hub_speed_mbps.unwrap_or(0) =>
            {
                (peer_p, Some(p))
            }
            Some(peer_p) => (p, Some(peer_p)),
            None => (p, None),
        };

        let is_hi_usb3 = p_hi.hub_speed_mbps.unwrap_or(0) >= 5000;
        let usb3_port_id = if is_hi_usb3 {
            Some(p_hi.id.clone())
        } else {
            None
        };
        let usb2_port_id = if !is_hi_usb3 {
            Some(p_hi.id.clone())
        } else {
            p_lo.map(|l| l.id.clone())
        };

        let max_speed_mbps = p_hi.hub_speed_mbps;
        let (max_speed_tier, max_speed_label) = SpeedTier::from_mbps(max_speed_mbps, None);

        // Prefer hotplug if either peer reports hotplug
        let connect_type = if p_hi.connect_type == "hotplug"
            || p_lo.map(|l| l.connect_type == "hotplug").unwrap_or(false)
        {
            "hotplug".to_string()
        } else if p_hi.connect_type != "unknown" {
            p_hi.connect_type.clone()
        } else {
            p_lo.map(|l| l.connect_type.clone())
                .unwrap_or_else(|| "unknown".to_string())
        };

        // Pick whichever peer currently has an attached device
        let device = p_hi
            .device
            .clone()
            .or_else(|| p_lo.and_then(|l| l.device.clone()));

        let state = if device.is_some() {
            Some("configured".to_string())
        } else {
            p_hi.state.clone().or_else(|| p_lo.and_then(|l| l.state.clone()))
        };

        let over_current_count = p_hi.over_current_count.unwrap_or(0)
            + p_lo.and_then(|l| l.over_current_count).unwrap_or(0);

        let physical_location = p_hi
            .physical_location
            .clone()
            .or_else(|| p_lo.and_then(|l| l.physical_location.clone()));

        let location_raw = p_hi
            .location_raw
            .clone()
            .or_else(|| p_lo.and_then(|l| l.location_raw.clone()));

        let loc_hint = physical_location
            .as_ref()
            .map(|l| l.describe())
            .filter(|s| s != "Unknown location");

        let default_label = if connect_type == "hardwired" {
            format!("Internal Port {}", p_hi.port_number)
        } else if let Some(loc) = loc_hint {
            format!("Port {} ({loc})", p_hi.port_number)
        } else {
            format!("Port {}", p_hi.port_number)
        };

        result.push(PhysicalUsbPort {
            storage_key: format!("{pci_address}/{}", p_hi.id),
            id: p_hi.id.clone(),
            display_label: default_label.clone(),
            default_label,
            nickname: None,
            port_number: p_hi.port_number,
            usb2_port_id,
            usb3_port_id,
            max_speed_mbps,
            max_speed_tier,
            max_speed_label,
            verified_max_speed_mbps: None,
            connect_type,
            state,
            over_current_count,
            physical_location,
            location_raw,
            sysfs_path: p_hi.sysfs_path.clone(),
            device,
        });
    }

    // Sort: occupied first, then hotplug, then hardwired, then not used; tie-break by port number
    result.sort_by_key(|p| {
        let rank = if p.device.is_some() {
            0
        } else if p.connect_type == "hotplug" {
            1
        } else if p.connect_type == "hardwired" {
            2
        } else {
            3
        };
        (rank, p.port_number, p.id.clone())
    });

    result
}

struct ControllerMeta {
    pci_address: String,
    name: String,
    vendor_name: Option<String>,
    device_name: Option<String>,
    driver: Option<String>,
    controller_type: String,
}

fn read_controller_info(pci_dir: &Path) -> (String, ControllerMeta) {
    let ids = HwIds::global();
    let pci_address = pci_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    let vendor_hex = read_attr(pci_dir, "vendor");
    let device_hex = read_attr(pci_dir, "device");
    let driver = read_symlink_basename(&pci_dir.join("driver"));

    let (vendor_name, device_name) = match (vendor_hex.as_deref(), device_hex.as_deref()) {
        (Some(v), Some(d)) => ids.pci_pair(v, d),
        (Some(v), None) => (ids.pci_vendor(v), None),
        _ => (None, None),
    };

    let controller_type = match driver.as_deref() {
        Some("xhci_hcd") | Some("xhci-pci") | Some("xhci-hcd") => "xHCI (USB 3.x)".to_string(),
        Some("ehci-pci") | Some("ehci_hcd") | Some("ehci-platform") => "EHCI (USB 2.0)".to_string(),
        Some("ohci-pci") | Some("ohci_hcd") => "OHCI (USB 1.1)".to_string(),
        Some("uhci_hcd") => "UHCI (USB 1.1)".to_string(),
        Some("dwc3") | Some("dwc2") => "DesignWare USB".to_string(),
        Some(other) => other.to_string(),
        None => "USB Controller".to_string(),
    };

    let name = format_vendor_device(vendor_name.as_deref(), device_name.as_deref())
        .or_else(|| vendor_name.as_deref().map(|v| format!("{v} {controller_type}")))
        .unwrap_or_else(|| format!("{controller_type} ({pci_address})"));

    (
        pci_address.clone(),
        ControllerMeta {
            pci_address,
            name,
            vendor_name,
            device_name,
            driver,
            controller_type,
        },
    )
}

fn read_usb_device(dev_dir: &Path, sys_name: &str, is_root_hub: bool) -> Option<UsbDevice> {
    if !dev_dir.exists() {
        return None;
    }

    let ids = HwIds::global();
    let vendor_id = read_attr(dev_dir, "idVendor").unwrap_or_else(|| "0000".to_string());
    let product_id = read_attr(dev_dir, "idProduct").unwrap_or_else(|| "0000".to_string());
    let (vendor_name, product_name) = ids.usb_pair(&vendor_id, &product_id);

    let manufacturer = read_attr(dev_dir, "manufacturer");
    let product = read_attr(dev_dir, "product");
    let serial = read_attr(dev_dir, "serial");
    let bcd_device = read_attr(dev_dir, "bcdDevice");
    let usb_version = read_attr(dev_dir, "version");

    let bus_num = read_u32(dev_dir, "busnum").unwrap_or(0);
    let dev_num = read_u32(dev_dir, "devnum").unwrap_or(0);
    let devpath = read_attr(dev_dir, "devpath").unwrap_or_else(|| "0".to_string());

    let device_class = read_hex_u8(dev_dir, "bDeviceClass").unwrap_or(0);
    let device_subclass = read_hex_u8(dev_dir, "bDeviceSubClass").unwrap_or(0);
    let device_protocol = read_hex_u8(dev_dir, "bDeviceProtocol").unwrap_or(0);
    let class_name = usb_class_name(device_class, device_subclass, device_protocol).into_owned();
    let is_hub = is_root_hub || device_class == 0x09;

    let speed_mbps = read_attr(dev_dir, "speed").and_then(|s| {
        if s == "1.5" {
            Some(1)
        } else {
            s.parse::<f64>().ok().map(|v| v.round() as u32)
        }
    });
    let rx_lanes = read_u32(dev_dir, "rx_lanes");
    let tx_lanes = read_u32(dev_dir, "tx_lanes");
    let (speed_tier, speed_label) = SpeedTier::from_mbps(speed_mbps, tx_lanes);

    let max_power_ma = read_attr(dev_dir, "bMaxPower").and_then(parse_max_power_ma);
    let bm_attributes = read_hex_u8(dev_dir, "bmAttributes");
    let self_powered = bm_attributes.map(|b| (b & 0x40) != 0).unwrap_or(false);
    let remote_wakeup = bm_attributes.map(|b| (b & 0x20) != 0).unwrap_or(false);

    let power_dir = dev_dir.join("power");
    let runtime_pm_status = read_attr(&power_dir, "runtime_status");
    let runtime_pm_control = read_attr(&power_dir, "control");
    let autosuspend_delay_ms = read_attr(&power_dir, "autosuspend_delay_ms");
    let active_duration_ms = read_u64(&power_dir, "runtime_active_time");
    let connected_duration_ms = read_u64(&power_dir, "connected_duration");
    let wakeup_enabled = read_attr(&power_dir, "wakeup");

    let driver = read_symlink_basename(&dev_dir.join("driver"));
    let removable = read_attr(dev_dir, "removable");
    let authorized = read_u32(dev_dir, "authorized").map(|v| v != 0);
    let configuration = read_attr(dev_dir, "configuration");
    let num_configurations = read_u32(dev_dir, "bNumConfigurations").map(|v| v as u8);
    let num_interfaces = read_u32(dev_dir, "bNumInterfaces").map(|v| v as u8);
    let max_packet_size_0 = read_u32(dev_dir, "bMaxPacketSize0").map(|v| v as u16);
    let urbnum = read_u64(dev_dir, "urbnum");
    let maxchild = read_u32(dev_dir, "maxchild").unwrap_or(0);
    let ltm_capable = read_attr(dev_dir, "ltm_capable").map(|s| s == "yes" || s == "1");
    let physical_location = read_physical_location(&dev_dir.join("physical_location"));

    // Parse raw binary descriptors (including BOS / SuperSpeed capabilities!)
    let desc_bytes = fs::read(dev_dir.join("descriptors")).unwrap_or_default();
    let parsed_desc = parse_usb_descriptors(&desc_bytes);

    // Interfaces
    let interfaces = read_interfaces(dev_dir, sys_name);

    // Ports (for root hubs and external hubs)
    let ports = if is_hub || maxchild > 0 {
        read_hub_ports(dev_dir, sys_name, speed_mbps)
    } else {
        Vec::new()
    };

    let raw_sysfs = collect_raw_sysfs(dev_dir);

    Some(UsbDevice {
        sys_name: sys_name.to_string(),
        sysfs_path: dev_dir.to_string_lossy().to_string(),
        bus_num,
        dev_num,
        devpath,
        is_root_hub,
        is_hub,
        vendor_id,
        product_id,
        vendor_name,
        product_name,
        manufacturer,
        product,
        serial,
        bcd_device,
        usb_version,
        device_class,
        device_subclass,
        device_protocol,
        class_name,
        speed_mbps,
        speed_label,
        speed_tier,
        rx_lanes,
        tx_lanes,
        bos_max_speed_mbps: parsed_desc.bos_max_speed_mbps,
        bos_supports_usb2_ext: parsed_desc.bos_supports_usb2_ext,
        bos_supports_ss: parsed_desc.bos_supports_ss,
        bos_supports_ss_plus: parsed_desc.bos_supports_ss_plus,
        ltm_capable,
        max_power_ma,
        self_powered,
        remote_wakeup,
        bm_attributes,
        runtime_pm_status,
        runtime_pm_control,
        autosuspend_delay_ms,
        active_duration_ms,
        connected_duration_ms,
        wakeup_enabled,
        driver,
        removable,
        authorized,
        configuration,
        num_configurations,
        num_interfaces,
        max_packet_size_0,
        urbnum,
        maxchild,
        physical_location,
        interfaces,
        ports,
        descriptor_bytes_len: desc_bytes.len(),
        descriptor_summary: parsed_desc.summary,
        raw_sysfs,
    })
}

fn parse_max_power_ma(raw: String) -> Option<u32> {
    let digits: String = raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok()
}

fn read_physical_location(dir: &Path) -> Option<PhysicalLocation> {
    if !dir.is_dir() {
        return None;
    }
    let panel = read_attr(dir, "panel");
    let horizontal_position = read_attr(dir, "horizontal_position");
    let vertical_position = read_attr(dir, "vertical_position");
    let dock = read_attr(dir, "dock");
    let lid = read_attr(dir, "lid");
    if panel.is_none()
        && horizontal_position.is_none()
        && vertical_position.is_none()
        && dock.is_none()
        && lid.is_none()
    {
        None
    } else {
        Some(PhysicalLocation {
            panel,
            horizontal_position,
            vertical_position,
            dock,
            lid,
        })
    }
}

fn read_interfaces(dev_dir: &Path, dev_sys_name: &str) -> Vec<UsbInterface> {
    let mut interfaces = Vec::new();
    let Ok(entries) = fs::read_dir(dev_dir) else {
        return interfaces;
    };

    let prefix = if let Some(bus) = dev_sys_name.strip_prefix("usb") {
        format!("{bus}-0:")
    } else {
        format!("{dev_sys_name}:")
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(&prefix) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let interface_number = read_hex_u8(&path, "bInterfaceNumber").unwrap_or(0);
        let alternate_setting = read_hex_u8(&path, "bAlternateSetting").unwrap_or(0);
        let interface_class = read_hex_u8(&path, "bInterfaceClass").unwrap_or(0);
        let interface_subclass = read_hex_u8(&path, "bInterfaceSubClass").unwrap_or(0);
        let interface_protocol = read_hex_u8(&path, "bInterfaceProtocol").unwrap_or(0);
        let class_name = usb_class_name(interface_class, interface_subclass, interface_protocol).into_owned();
        let description = read_attr(&path, "interface");
        let driver = read_symlink_basename(&path.join("driver"));
        let endpoints = read_endpoints(&path);
        let device_nodes = find_interface_device_nodes(&path);

        interfaces.push(UsbInterface {
            sys_name: name,
            interface_number,
            alternate_setting,
            interface_class,
            interface_subclass,
            interface_protocol,
            class_name,
            description,
            driver,
            device_nodes,
            endpoints,
        });
    }

    interfaces.sort_by_key(|i| (i.interface_number, i.alternate_setting));
    interfaces
}

fn read_endpoints(iface_dir: &Path) -> Vec<UsbEndpoint> {
    let mut eps = Vec::new();
    let Ok(entries) = fs::read_dir(iface_dir) else {
        return eps;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("ep_") {
            continue;
        }
        let path = entry.path();
        let address = read_attr(&path, "bEndpointAddress").unwrap_or(name);
        let direction = read_attr(&path, "direction")
            .unwrap_or_else(|| "unknown".to_string())
            .to_uppercase();
        let transfer_type = read_attr(&path, "type").unwrap_or_else(|| "Unknown".to_string());
        let max_packet_size = read_hex_u16(&path, "wMaxPacketSize").unwrap_or(0);
        let interval = read_attr(&path, "interval").unwrap_or_else(|| "-".to_string());
        eps.push(UsbEndpoint {
            address,
            direction,
            transfer_type,
            max_packet_size,
            interval,
        });
    }
    eps.sort_by(|a, b| a.address.cmp(&b.address));
    eps
}

/// Discover associated `/dev/*` or class device nodes beneath a USB interface (depth-bounded).
fn find_interface_device_nodes(iface_dir: &Path) -> Vec<String> {
    let mut nodes = Vec::new();
    collect_dev_nodes_recursive(iface_dir, 0, &mut nodes);
    nodes.sort();
    nodes.dedup();
    nodes
}

fn collect_dev_nodes_recursive(dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 4 || out.len() >= 12 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_dir() {
            continue;
        }
        if matches!(
            name.as_str(),
            "power" | "subsystem" | "driver" | "firmware_node" | "ep_00"
        ) || name.starts_with("ep_")
            || name.contains("-port")
        {
            continue;
        }

        // Check for uevent DEVNAME=
        if let Some(uevent) = read_attr(&path, "uevent") {
            for line in uevent.lines() {
                if let Some(devname) = line.strip_prefix("DEVNAME=") {
                    out.push(format!("/dev/{devname}"));
                } else if let Some(iface) = line.strip_prefix("INTERFACE=") {
                    out.push(format!("net:{iface}"));
                }
            }
        }

        collect_dev_nodes_recursive(&path, depth + 1, out);
    }
}

/// Read all `*-portN` directories under a hub's interface (including empty/unplugged ports!).
fn read_hub_ports(hub_dir: &Path, hub_sys_name: &str, hub_speed_mbps: Option<u32>) -> Vec<UsbPort> {
    let mut ports = Vec::new();
    let Ok(entries) = fs::read_dir(hub_dir) else {
        return ports;
    };

    // Ports live inside the hub's interface directory (e.g., `3-0:1.0/usb3-port1` or `5-1:1.0/5-1-port1`)
    let mut port_dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.contains(':') {
            continue;
        }
        let iface_path = entry.path();
        if let Ok(sub_entries) = fs::read_dir(&iface_path) {
            for sub in sub_entries.flatten() {
                let sub_name = sub.file_name().to_string_lossy().to_string();
                if sub_name.contains("-port") && sub.path().is_dir() {
                    port_dirs.push((sub_name, sub.path()));
                }
            }
        }
    }

    for (port_id, port_path) in port_dirs {
        let port_number = port_id
            .rsplit("-port")
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0);

        let connect_type =
            read_attr(&port_path, "connect_type").unwrap_or_else(|| "unknown".to_string());
        let state = read_attr(&port_path, "state");
        let over_current_count = read_u32(&port_path, "over_current_count");
        let peer_port = read_symlink_basename(&port_path.join("peer"));
        let physical_location = read_physical_location(&port_path.join("physical_location"));
        let location_raw = read_attr(&port_path, "location");

        let device = if let Ok(target) = fs::canonicalize(port_path.join("device")) {
            let child_name = target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            read_usb_device(&target, &child_name, false).map(Arc::new)
        } else {
            None
        };

        ports.push(UsbPort {
            id: port_id,
            port_number,
            sysfs_path: port_path.to_string_lossy().to_string(),
            hub_sys_name: hub_sys_name.to_string(),
            hub_speed_mbps,
            connect_type,
            state,
            over_current_count,
            peer_port,
            physical_location,
            location_raw,
            device,
        });
    }

    ports.sort_by_key(|p| p.port_number);
    ports
}

// ============================================================================
// Binary USB Descriptor Parser (including BOS / SuperSpeed Capabilities)
// ============================================================================

#[derive(Default)]
pub struct ParsedDescriptors {
    pub bos_max_speed_mbps: Option<u32>,
    pub bos_supports_usb2_ext: bool,
    pub bos_supports_ss: bool,
    pub bos_supports_ss_plus: bool,
    pub summary: Vec<String>,
}

pub fn parse_usb_descriptors(data: &[u8]) -> ParsedDescriptors {
    let mut out = ParsedDescriptors::default();
    let mut i = 0;

    while i + 2 <= data.len() {
        let len = data[i] as usize;
        let desc_type = data[i + 1];
        if len < 2 || i + len > data.len() {
            break;
        }
        let chunk = &data[i..i + len];

        match desc_type {
            0x01 if len >= 18 => {
                let bcd_usb = u16::from_le_bytes([chunk[2], chunk[3]]);
                let vid = u16::from_le_bytes([chunk[8], chunk[9]]);
                let pid = u16::from_le_bytes([chunk[10], chunk[11]]);
                out.summary.push(format!(
                    "Device Descriptor: USB {:x}.{:02x}, VID:PID {:04x}:{:04x}, EP0 max packet {}B",
                    bcd_usb >> 8,
                    bcd_usb & 0xff,
                    vid,
                    pid,
                    chunk[7]
                ));
            }
            0x02 if len >= 9 => {
                let total_len = u16::from_le_bytes([chunk[2], chunk[3]]);
                let num_ifaces = chunk[4];
                let cfg_val = chunk[5];
                let bm_attr = chunk[7];
                let max_pwr_raw = chunk[8];
                out.summary.push(format!(
                    "Configuration #{cfg_val}: {num_ifaces} {}, total {total_len}B, attr 0x{bm_attr:02x}, raw power field {max_pwr_raw}",
                    plural(num_ifaces as usize, "interface", "interfaces")
                ));
            }
            0x04 if len >= 9 => {
                let iface_num = chunk[2];
                let alt = chunk[3];
                let num_ep = chunk[4];
                let cls = chunk[5];
                let sub = chunk[6];
                let proto = chunk[7];
                out.summary.push(format!(
                    "Interface #{iface_num} (alt {alt}): {} (0x{cls:02x}/0x{sub:02x}/0x{proto:02x}), {num_ep} {}",
                    usb_class_name(cls, sub, proto),
                    plural(num_ep as usize, "endpoint", "endpoints")
                ));
            }
            0x05 if len >= 7 => {
                let ep_addr = chunk[2];
                let dir = if (ep_addr & 0x80) != 0 { "IN" } else { "OUT" };
                let xfer = match chunk[3] & 0x03 {
                    0 => "Control",
                    1 => "Isochronous",
                    2 => "Bulk",
                    _ => "Interrupt",
                };
                let max_pkt = u16::from_le_bytes([chunk[4], chunk[5]]) & 0x07ff;
                out.summary.push(format!(
                    "Endpoint 0x{ep_addr:02x} ({dir} {xfer}): max packet {max_pkt}B, interval {}",
                    chunk[6]
                ));
            }
            0x0b if len >= 8 => {
                out.summary.push(format!(
                    "Interface Association: first iface {}, count {}, class 0x{:02x}",
                    chunk[2], chunk[3], chunk[4]
                ));
            }
            0x0f if len >= 5 => {
                let num_caps = chunk[4];
                out.summary.push(format!(
                    "BOS (Binary Object Store): {num_caps} device capability {}",
                    plural(num_caps as usize, "descriptor", "descriptors")
                ));
            }
            0x10 if len >= 3 => {
                let cap_type = chunk[2];
                match cap_type {
                    0x02 if len >= 7 => {
                        out.bos_supports_usb2_ext = true;
                        let attrs = u32::from_le_bytes([chunk[3], chunk[4], chunk[5], chunk[6]]);
                        let lpm = (attrs & 0x02) != 0;
                        out.summary.push(format!(
                            "BOS Capability: USB 2.0 Extension (LPM: {})",
                            if lpm { "Yes" } else { "No" }
                        ));
                    }
                    0x03 if len >= 10 => {
                        out.bos_supports_ss = true;
                        let speeds = u16::from_le_bytes([chunk[4], chunk[5]]);
                        let mut supported = Vec::new();
                        if (speeds & 0x01) != 0 {
                            supported.push("1.5M");
                        }
                        if (speeds & 0x02) != 0 {
                            supported.push("12M");
                        }
                        if (speeds & 0x04) != 0 {
                            supported.push("480M");
                        }
                        if (speeds & 0x08) != 0 {
                            supported.push("5G");
                            out.bos_max_speed_mbps = Some(out.bos_max_speed_mbps.unwrap_or(0).max(5000));
                        }
                        out.summary.push(format!(
                            "BOS Capability: SuperSpeed USB (supported speeds: {})",
                            supported.join(", ")
                        ));
                    }
                    0x0a if len >= 12 => {
                        out.bos_supports_ss_plus = true;
                        out.bos_max_speed_mbps = Some(out.bos_max_speed_mbps.unwrap_or(0).max(10000));
                        out.summary
                            .push("BOS Capability: SuperSpeedPlus (10 Gbps / 20 Gbps)".to_string());
                    }
                    0x05 => {
                        out.summary.push("BOS Capability: Container ID".to_string());
                    }
                    0x0d => {
                        out.summary.push("BOS Capability: Billboard (USB-C Alt Mode)".to_string());
                    }
                    _ => {
                        out.summary
                            .push(format!("BOS Capability: type 0x{cap_type:02x} ({len}B)"));
                    }
                }
            }
            0x21 => {
                out.summary.push(format!("HID Descriptor ({len}B)"));
            }
            0x30 if len >= 6 => {
                out.summary.push(format!(
                    "SuperSpeed Endpoint Companion: max burst {}",
                    chunk[2]
                ));
            }
            _ => {}
        }

        i += len;
    }

    out
}
