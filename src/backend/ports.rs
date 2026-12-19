use crate::backend::hwids::{HwIds, format_vendor_device};
use crate::backend::model::{AudioJack, NetworkPort, NvmeSlot, SataPort};
use crate::backend::sysfs::{read_attr, read_symlink_basename, read_trimmed, read_u32, read_u64};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

const NET_ROOT: &str = "/sys/class/net";
const ASOUND_ROOT: &str = "/proc/asound";
const ATA_PORT_ROOT: &str = "/sys/class/ata_port";
const ATA_LINK_ROOT: &str = "/sys/class/ata_link";
const NVME_ROOT: &str = "/sys/class/nvme";

// ============================================================================
// Network Ports (Wired Ethernet RJ45 + Wireless Adapters backed by hardware)
// ============================================================================

pub fn scan_network_ports() -> Vec<NetworkPort> {
    scan_network_ports_from(Path::new(NET_ROOT))
}

pub fn scan_network_ports_from(net_root: &Path) -> Vec<NetworkPort> {
    let Ok(entries) = fs::read_dir(net_root) else {
        return Vec::new();
    };
    let ids = HwIds::global();
    let mut ports = Vec::new();

    for entry in entries.flatten() {
        let iface = entry.file_name().to_string_lossy().to_string();
        if iface == "lo" {
            continue;
        }
        let path = entry.path();
        let device_link = path.join("device");
        // Skip virtual interfaces (tailscale0, docker0, veth*, bridges) that have no backing device
        if !device_link.exists() {
            continue;
        }

        let dev_real = fs::canonicalize(&device_link).unwrap_or(device_link);
        let dev_basename = dev_real
            .file_name()
            .map(|n| n.to_string_lossy().to_string());
        // Skip tun/tap/virtual placeholder devices
        if dev_basename.as_deref() == Some("device") || dev_real.to_string_lossy().contains("/virtual/") {
            continue;
        }

        let is_wireless = path.join("wireless").is_dir() || path.join("phy80211").exists();
        let kind_label = if is_wireless {
            "Wi-Fi Adapter".to_string()
        } else {
            "Ethernet (RJ45)".to_string()
        };

        let operstate = read_attr(&path, "operstate").unwrap_or_else(|| "unknown".to_string());
        let carrier = read_u32(&path, "carrier").map(|c| c == 1);
        let connected = carrier == Some(true) || operstate == "up";

        // sysfs reports -1 when unplugged / unknown on some NICs
        let speed_mbps = read_attr(&path, "speed")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|&v| v > 0)
            .map(|v| v as u32);
        let duplex = read_attr(&path, "duplex").filter(|d| d != "unknown");
        let mac_address = read_attr(&path, "address");
        let mtu = read_u32(&path, "mtu");
        let driver = read_symlink_basename(&dev_real.join("driver"));

        let vendor_hex = read_attr(&dev_real, "vendor");
        let device_hex = read_attr(&dev_real, "device");
        let hardware_name = match (vendor_hex.as_deref(), device_hex.as_deref()) {
            (Some(v), Some(d)) => {
                let (vn, dn) = ids.pci_pair(v, d);
                format_vendor_device(vn.as_deref(), dn.as_deref())
            }
            _ => None,
        };

        ports.push(NetworkPort {
            interface_name: iface,
            nickname: None,
            is_wireless,
            kind_label,
            connected,
            operstate,
            speed_mbps,
            duplex,
            mac_address,
            mtu,
            driver,
            pci_address: dev_basename,
            hardware_name,
            sysfs_path: path.to_string_lossy().to_string(),
        });
    }

    // Wired ports first, then connected before disconnected
    ports.sort_by(|a, b| {
        a.is_wireless
            .cmp(&b.is_wireless)
            .then(b.connected.cmp(&a.connected))
            .then(a.interface_name.cmp(&b.interface_name))
    });
    ports
}

// ============================================================================
// Physical Audio Jacks (3.5mm & Optical S/PDIF via HDA codecs + amixer)
// ============================================================================

pub fn scan_audio_jacks() -> Vec<AudioJack> {
    scan_audio_jacks_from(Path::new(ASOUND_ROOT))
}

pub fn scan_audio_jacks_from(asound_root: &Path) -> Vec<AudioJack> {
    let Ok(entries) = fs::read_dir(asound_root) else {
        return Vec::new();
    };
    let mut jacks = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(idx_str) = name.strip_prefix("card") else {
            continue;
        };
        let Ok(card_index) = idx_str.parse::<u32>() else {
            continue;
        };
        let card_dir = entry.path();
        if !card_dir.is_dir() {
            continue;
        }

        let Ok(card_entries) = fs::read_dir(&card_dir) else {
            continue;
        };
        let card_id = read_trimmed(&card_dir.join("id")).unwrap_or_else(|| name.clone());
        let jack_states = query_jack_states(card_index);

        for ce in card_entries.flatten() {
            let cname = ce.file_name().to_string_lossy().to_string();
            if !cname.starts_with("codec#") {
                continue;
            }
            let Ok(text) = fs::read_to_string(ce.path()) else {
                continue;
            };
            let parsed = parse_hda_codec_jacks(card_index, &card_id, &text, &jack_states);
            jacks.extend(parsed);
        }
    }

    // Sort: analog external jacks first (front then rear), then SPDIF, then node id
    jacks.sort_by(|a, b| {
        let rank = |j: &AudioJack| {
            let type_r = if j.jack_type.contains("SPDIF") { 1 } else { 0 };
            let loc_r = if j.location.contains("Front") {
                0
            } else if j.location.contains("Rear") {
                1
            } else {
                2
            };
            (j.card_index, type_r, loc_r, j.node_id.clone())
        };
        rank(a).cmp(&rank(b))
    });
    jacks
}

fn query_jack_states(card_index: u32) -> HashMap<String, bool> {
    let from_dev = query_alsa_jack_states_ioctl(card_index);
    if !from_dev.is_empty() {
        return from_dev;
    }
    query_amixer_jack_states(card_index)
}

/// Query ALSA card jack presence directly via `/dev/snd/controlC<N>` ioctls so live 3.5mm
/// jack sensing works inside Flatpak without needing `amixer` installed in the runtime.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn query_alsa_jack_states_ioctl(card_index: u32) -> HashMap<String, bool> {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    // Linux 64-bit <sound/asound.h> ABI constants
    const SNDRV_CTL_IOCTL_ELEM_LIST: libc::c_ulong = 0xc050_5510;
    const SNDRV_CTL_IOCTL_ELEM_READ: libc::c_ulong = 0xc4c8_5512;
    const SNDRV_CTL_ELEM_IFACE_CARD: libc::c_int = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SndCtlElemId {
        numid: u32,
        iface: libc::c_int,
        device: u32,
        subdevice: u32,
        name: [u8; 44],
        index: u32,
    }

    #[repr(C)]
    struct SndCtlElemList {
        offset: u32,
        space: u32,
        used: u32,
        count: u32,
        pids: *mut SndCtlElemId,
        reserved: [u8; 50],
    }

    #[repr(C)]
    struct SndCtlElemValue {
        id: SndCtlElemId,
        indirect: u32,
        _pad: u32,
        value: [libc::c_long; 128],
        reserved: [u8; 128],
    }

    const _: () = assert!(std::mem::size_of::<SndCtlElemId>() == 64);
    const _: () = assert!(std::mem::size_of::<SndCtlElemList>() == 80);
    const _: () = assert!(std::mem::size_of::<SndCtlElemValue>() == 1224);

    let dev_path = format!("/dev/snd/controlC{card_index}");
    let Ok(file) = OpenOptions::new().read(true).open(&dev_path) else {
        return HashMap::new();
    };
    let fd = file.as_raw_fd();

    // First call with space=0 to discover how many control elements exist
    let mut list = SndCtlElemList {
        offset: 0,
        space: 0,
        used: 0,
        count: 0,
        pids: std::ptr::null_mut(),
        reserved: [0u8; 50],
    };
    if unsafe { libc::ioctl(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &mut list) } < 0 || list.count == 0 {
        return HashMap::new();
    }

    let total = list.count.min(1024) as usize;
    let mut ids = vec![
        SndCtlElemId {
            numid: 0,
            iface: 0,
            device: 0,
            subdevice: 0,
            name: [0u8; 44],
            index: 0,
        };
        total
    ];
    list.space = total as u32;
    list.pids = ids.as_mut_ptr();
    if unsafe { libc::ioctl(fd, SNDRV_CTL_IOCTL_ELEM_LIST, &mut list) } < 0 {
        return HashMap::new();
    }

    let mut states = HashMap::new();
    let used = (list.used as usize).min(ids.len());
    for id in &ids[..used] {
        if id.iface != SNDRV_CTL_ELEM_IFACE_CARD {
            continue;
        }
        let end = id.name.iter().position(|&b| b == 0).unwrap_or(id.name.len());
        let Ok(name) = std::str::from_utf8(&id.name[..end]) else {
            continue;
        };
        if !name.contains("Jack") {
            continue;
        }

        let mut val = SndCtlElemValue {
            id: *id,
            indirect: 0,
            _pad: 0,
            value: [0; 128],
            reserved: [0u8; 128],
        };
        if unsafe { libc::ioctl(fd, SNDRV_CTL_IOCTL_ELEM_READ, &mut val) } == 0 {
            states.insert(name.to_string(), val.value[0] != 0);
        }
    }

    states
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
fn query_alsa_jack_states_ioctl(_card_index: u32) -> HashMap<String, bool> {
    HashMap::new()
}

fn query_amixer_jack_states(card_index: u32) -> HashMap<String, bool> {
    let output = Command::new("amixer")
        .args(["-c", &card_index.to_string(), "contents"])
        .output();
    let Ok(out) = output else {
        return HashMap::new();
    };
    if !out.status.success() {
        return HashMap::new();
    }
    parse_amixer_jack_contents(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_amixer_jack_contents(text: &str) -> HashMap<String, bool> {
    let mut map = HashMap::new();
    let mut current_name: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("numid=") {
            current_name = None;
            if let Some(pos) = trimmed.find("name='") {
                let rest = &trimmed[pos + 6..];
                if let Some(end) = rest.find('\'') {
                    let n = &rest[..end];
                    if n.contains("Jack") {
                        current_name = Some(n.to_string());
                    }
                }
            }
        } else if let Some(val_part) = trimmed.strip_prefix(": values=")
            && let Some(name) = current_name.take()
        {
            let on = val_part.trim().starts_with("on");
            map.insert(name, on);
        }
    }
    map
}

pub fn parse_hda_codec_jacks(
    card_index: u32,
    card_name: &str,
    codec_text: &str,
    jack_states: &HashMap<String, bool>,
) -> Vec<AudioJack> {
    let mut jacks = Vec::new();
    let mut codec_name = card_name.to_string();
    let mut current_node: Option<String> = None;
    let mut pin_hex: Option<String> = None;
    let mut pin_desc: Option<String> = None;
    let mut conn = String::new();
    let mut color = String::new();
    let mut no_presence = false;

    let flush = |jacks: &mut Vec<AudioJack>,
                 codec_name: &str,
                 node: &mut Option<String>,
                 pin_hex: &mut Option<String>,
                 pin_desc: &mut Option<String>,
                 conn: &mut String,
                 color: &mut String,
                 no_presence: &mut bool| {
        if let (Some(node_id), Some(hex), Some(desc)) = (node.take(), pin_hex.take(), pin_desc.take())
        {
            // Only physical external jacks (skip [N/A] and Internal HDMI digital pins already shown in Displays)
            if desc.starts_with("[Jack]") && !desc.contains("Int HDMI") && !desc.contains("Int DP") {
                let (jack_type, location) = match desc
                    .trim_start_matches("[Jack]")
                    .trim()
                    .split_once(" at ")
                {
                    Some((t, l)) => (t.trim().to_string(), l.trim().to_string()),
                    None => (desc.trim_start_matches("[Jack]").trim().to_string(), "Unknown".to_string()),
                };

                let connector = match conn.as_str() {
                    "1/8" => "3.5mm (1/8\")".to_string(),
                    "1/4" => "6.35mm (1/4\")".to_string(),
                    "Optical" => "Optical (S/PDIF)".to_string(),
                    "RCA" => "RCA".to_string(),
                    other if !other.is_empty() && other != "Unknown" => other.to_string(),
                    _ if jack_type.contains("SPDIF") => "Optical (S/PDIF)".to_string(),
                    _ => "Audio Jack".to_string(),
                };

                let direction = if jack_type.contains("Mic") || jack_type.contains("Line In") {
                    "Input".to_string()
                } else {
                    "Output".to_string()
                };

                let label = if !color.is_empty() && color != "Unknown" {
                    format!("{jack_type} ({color})")
                } else {
                    jack_type.clone()
                };

                let (plugged_in, is_phantom) =
                    match_amixer_jack_state(&jack_type, &location, color.as_str(), *no_presence, jack_states);

                jacks.push(AudioJack {
                    card_index,
                    card_name: card_name.to_string(),
                    codec_name: codec_name.to_string(),
                    node_id,
                    label,
                    jack_type,
                    connector,
                    color: if color.is_empty() { "Unknown".to_string() } else { color.clone() },
                    location,
                    direction,
                    plugged_in,
                    phantom: is_phantom,
                    pin_default_hex: hex,
                });
            }
        }
        conn.clear();
        color.clear();
        *no_presence = false;
    };

    for line in codec_text.lines() {
        if let Some(c) = line.strip_prefix("Codec:") {
            codec_name = c.trim().to_string();
        } else if line.starts_with("Node ") {
            flush(
                &mut jacks,
                &codec_name,
                &mut current_node,
                &mut pin_hex,
                &mut pin_desc,
                &mut conn,
                &mut color,
                &mut no_presence,
            );
            current_node = line.split_whitespace().nth(1).map(String::from);
        } else if let Some(rest) = line.trim().strip_prefix("Pin Default ") {
            if let Some((hex, desc)) = rest.split_once(':') {
                pin_hex = Some(hex.trim().to_string());
                pin_desc = Some(desc.trim().to_string());
            }
        } else if line.trim().starts_with("Conn = ") {
            let trimmed = line.trim();
            for part in trimmed.split(',') {
                let p = part.trim();
                if let Some(v) = p.strip_prefix("Conn = ") {
                    conn = v.trim().to_string();
                } else if let Some(v) = p.strip_prefix("Color = ") {
                    color = v.trim().to_string();
                }
            }
        } else if line.contains("NO_PRESENCE") {
            no_presence = true;
        }
    }
    flush(
        &mut jacks,
        &codec_name,
        &mut current_node,
        &mut pin_hex,
        &mut pin_desc,
        &mut conn,
        &mut color,
        &mut no_presence,
    );

    jacks
}

fn match_amixer_jack_state(
    jack_type: &str,
    location: &str,
    color: &str,
    no_presence: bool,
    states: &HashMap<String, bool>,
) -> (Option<bool>, bool) {
    if no_presence || jack_type.contains("SPDIF") {
        return (None, true);
    }
    let is_front = location.contains("Front");
    let candidates: &[&str] = match (jack_type, is_front, color) {
        ("HP Out", true, _) => &["Front Headphone Jack", "Headphone Jack"],
        ("HP Out", false, _) => &["Headphone Jack", "Rear Headphone Jack"],
        ("Mic", true, _) => &["Front Mic Jack"],
        ("Mic", false, _) => &["Rear Mic Jack", "Mic Jack"],
        ("Line In", _, _) => &["Line Jack", "Line In Jack"],
        ("Line Out", _, "Green") => &["Line Out Front Jack", "Line Out Jack"],
        ("Line Out", _, "Black") => &["Line Out Surround Jack"],
        ("Line Out", _, "Orange") => &["Line Out CLFE Jack"],
        ("Line Out", _, "Grey") => &["Line Out Side Jack"],
        _ => &[],
    };
    for &c in candidates {
        if let Some(&val) = states.get(c) {
            return (Some(val), false);
        }
    }
    (None, false)
}

// ============================================================================
// Internal SATA / AHCI Ports
// ============================================================================

pub fn scan_sata_ports() -> Vec<SataPort> {
    scan_sata_ports_from(Path::new(ATA_PORT_ROOT), Path::new(ATA_LINK_ROOT))
}

pub fn scan_sata_ports_from(port_root: &Path, link_root: &Path) -> Vec<SataPort> {
    let Ok(entries) = fs::read_dir(port_root) else {
        return Vec::new();
    };
    let mut ports = Vec::new();

    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        let Some(num_str) = id.strip_prefix("ata") else {
            continue;
        };
        let Ok(port_no) = num_str.parse::<u32>() else {
            continue;
        };
        let path = entry.path();
        let link_dir = link_root.join(format!("link{port_no}"));
        let link_speed = read_attr(&link_dir, "sata_spd").filter(|s| s != "<unknown>");

        let dev = find_ata_device(&path.join("device"));

        let connected = dev.model.is_some() || link_speed.is_some();

        ports.push(SataPort {
            id,
            nickname: None,
            port_no,
            connected,
            link_speed,
            device_node: dev.device_node,
            model: dev.model,
            firmware_rev: dev.firmware_rev,
            capacity_bytes: dev.capacity_bytes,
            queue_depth: dev.queue_depth,
            sysfs_path: path.to_string_lossy().to_string(),
        });
    }

    ports.sort_by_key(|p| (!p.connected, p.port_no));
    ports
}

#[derive(Default)]
struct AtaDeviceInfo {
    device_node: Option<String>,
    model: Option<String>,
    firmware_rev: Option<String>,
    capacity_bytes: Option<u64>,
    queue_depth: Option<u32>,
}

fn find_ata_device(ata_dev_dir: &Path) -> AtaDeviceInfo {
    let Ok(entries) = fs::read_dir(ata_dev_dir) else {
        return AtaDeviceInfo::default();
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("host") {
            continue;
        }
        let Ok(targets) = fs::read_dir(e.path()) else {
            continue;
        };
        for t in targets.flatten() {
            let tname = t.file_name().to_string_lossy().to_string();
            if !tname.starts_with("target") {
                continue;
            }
            let Ok(luns) = fs::read_dir(t.path()) else {
                continue;
            };
            for lun in luns.flatten() {
                let lpath = lun.path();
                if !lpath.join("model").exists() {
                    continue;
                }
                let model = read_attr(&lpath, "model");
                let rev = read_attr(&lpath, "rev");
                let qd = read_u32(&lpath, "queue_depth");

                let mut dev_node = None;
                let mut capacity_bytes = None;
                let block_dir = lpath.join("block");
                if let Ok(blocks) = fs::read_dir(&block_dir)
                    && let Some(b) = blocks.flatten().next()
                {
                    let bname = b.file_name().to_string_lossy().to_string();
                    dev_node = Some(format!("/dev/{bname}"));
                    capacity_bytes = read_u64(&b.path(), "size").map(|s| s * 512);
                }
                return AtaDeviceInfo {
                    device_node: dev_node,
                    model,
                    firmware_rev: rev,
                    capacity_bytes,
                    queue_depth: qd,
                };
            }
        }
    }
    AtaDeviceInfo::default()
}

// ============================================================================
// M.2 / NVMe Drives & PCIe Slot Speeds
// ============================================================================

pub fn scan_nvme_slots() -> Vec<NvmeSlot> {
    scan_nvme_slots_from(Path::new(NVME_ROOT))
}

pub fn scan_nvme_slots_from(nvme_root: &Path) -> Vec<NvmeSlot> {
    let Ok(entries) = fs::read_dir(nvme_root) else {
        return Vec::new();
    };
    let ids = HwIds::global();
    let mut slots = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("nvme") {
            continue;
        }
        let path = entry.path();
        let model = read_attr(&path, "model").unwrap_or_else(|| name.clone());
        let serial = read_attr(&path, "serial");
        let firmware_rev = read_attr(&path, "firmware_rev");
        let transport = read_attr(&path, "transport");
        let state = read_attr(&path, "state");

        // Find first namespace for capacity & /dev/nvmeXn1
        let mut device_node = None;
        let mut capacity_bytes = None;
        if let Ok(sub) = fs::read_dir(&path) {
            for s in sub.flatten() {
                let sname = s.file_name().to_string_lossy().to_string();
                if sname.starts_with(&format!("{name}n")) {
                    device_node = Some(format!("/dev/{sname}"));
                    capacity_bytes = read_u64(&s.path(), "size").map(|sec| sec * 512);
                    break;
                }
            }
        }

        let dev_real = fs::canonicalize(path.join("device")).ok();
        let (
            pci_address,
            vendor_name,
            current_link_speed,
            max_link_speed,
            current_link_width,
            max_link_width,
            slot_max_link_speed,
            slot_max_link_width,
            path_max_link_speed,
            path_max_link_width,
            path_bottleneck_pci,
            is_cpu_direct,
            pcie_chain,
        ) = if let Some(dev_dir) = dev_real {
            let pci_addr = dev_dir.file_name().map(|n| n.to_string_lossy().to_string());
            let v_hex = read_attr(&dev_dir, "vendor");
            let v_name = v_hex.as_deref().and_then(|v| ids.pci_vendor(v));
            let cur_spd = read_attr(&dev_dir, "current_link_speed");
            let max_spd = read_attr(&dev_dir, "max_link_speed");
            let cur_w = read_u32(&dev_dir, "current_link_width");
            let max_w = read_u32(&dev_dir, "max_link_width");

            // Walk the entire upstream PCIe bridge chain (e.g. switch port -> switch upstream -> CPU root port)
            let upstream = walk_pcie_upstream_chain(&dev_dir);

            (
                pci_addr,
                v_name,
                cur_spd,
                max_spd,
                cur_w,
                max_w,
                upstream.slot_max_link_speed,
                upstream.slot_max_link_width,
                upstream.path_max_link_speed,
                upstream.path_max_link_width,
                upstream.path_bottleneck_pci,
                upstream.is_cpu_direct,
                upstream.pcie_chain,
            )
        } else {
            (
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                false,
                Vec::new(),
            )
        };

        slots.push(NvmeSlot {
            name,
            model,
            serial,
            firmware_rev,
            transport,
            state,
            capacity_bytes,
            device_node,
            pci_address,
            vendor_name,
            current_link_speed,
            max_link_speed,
            current_link_width,
            max_link_width,
            slot_max_link_speed,
            slot_max_link_width,
            path_max_link_speed,
            path_max_link_width,
            path_bottleneck_pci,
            is_cpu_direct,
            pcie_chain,
            sysfs_path: path.to_string_lossy().to_string(),
        });
    }

    slots.sort_by(|a, b| a.name.cmp(&b.name));
    slots
}

struct PcieUpstreamInfo {
    slot_max_link_speed: Option<String>,
    slot_max_link_width: Option<u32>,
    path_max_link_speed: Option<String>,
    path_max_link_width: Option<u32>,
    path_bottleneck_pci: Option<String>,
    is_cpu_direct: bool,
    pcie_chain: Vec<String>,
}

fn walk_pcie_upstream_chain(dev_dir: &Path) -> PcieUpstreamInfo {
    let mut cur = dev_dir.parent();
    let mut hops: Vec<(String, String, Option<u32>)> = Vec::new();
    let mut slot_max_link_speed = None;
    let mut slot_max_link_width = None;
    let mut min_speed: Option<(f64, String, String)> = None; // (gt_s, raw_speed, pci_addr)
    let mut min_width: Option<u32> = None;

    while let Some(dir) = cur {
        let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_string()) else {
            break;
        };
        // Stop once we leave PCI bridge directories (e.g. "pci0000:00")
        if name.starts_with("pci") || !name.contains(':') {
            break;
        }
        let spd = read_attr(dir, "max_link_speed");
        let w = read_u32(dir, "max_link_width");
        if spd.is_none() && w.is_none() {
            break;
        }

        if hops.is_empty() {
            slot_max_link_speed = spd.clone();
            slot_max_link_width = w;
        }

        if let Some(ref s) = spd {
            if let Some(gt_s) = pcie_speed_gt_s(s) {
                let replace = match &min_speed {
                    None => true,
                    Some((prev, _, _)) => gt_s < *prev,
                };
                if replace {
                    min_speed = Some((gt_s, s.clone(), name.clone()));
                }
            }
            hops.push((name.clone(), s.clone(), w));
        }

        if let Some(width) = w {
            min_width = Some(match min_width {
                None => width,
                Some(prev) => prev.min(width),
            });
        }

        cur = dir.parent();
    }

    let is_cpu_direct = hops.len() == 1;
    let pcie_chain = hops
        .into_iter()
        .map(|(addr, spd, w)| {
            let (pcie_gen, _) = pcie_speed_to_gen(&spd);
            let gen_str = pcie_gen
                .map(|g| format!("Gen {g}"))
                .unwrap_or_else(|| spd.clone());
            let w_str = w.map(|x| format!(" ×{x}")).unwrap_or_default();
            format!("{addr} ({gen_str}{w_str})")
        })
        .collect();

    let (path_max_link_speed, path_bottleneck_pci) = match min_speed {
        Some((_, s, addr)) => (Some(s), Some(addr)),
        None => (None, None),
    };

    PcieUpstreamInfo {
        slot_max_link_speed,
        slot_max_link_width,
        path_max_link_speed,
        path_max_link_width: min_width,
        path_bottleneck_pci,
        is_cpu_direct,
        pcie_chain,
    }
}

pub fn pcie_speed_gt_s(speed: &str) -> Option<f64> {
    speed
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
}

/// Convert PCIe GT/s strings like `"16.0 GT/s PCIe"` to a friendly generation label (`"PCIe 4.0"`).
pub fn pcie_speed_to_gen(speed: &str) -> (Option<u32>, String) {
    match pcie_speed_gt_s(speed) {
        Some(v) if v >= 60.0 => (Some(6), "PCIe 6.0 (64 GT/s)".to_string()),
        Some(v) if v >= 30.0 => (Some(5), "PCIe 5.0 (32 GT/s)".to_string()),
        Some(v) if v >= 15.0 => (Some(4), "PCIe 4.0 (16 GT/s)".to_string()),
        Some(v) if v >= 7.5 => (Some(3), "PCIe 3.0 (8 GT/s)".to_string()),
        Some(v) if v >= 4.5 => (Some(2), "PCIe 2.0 (5 GT/s)".to_string()),
        Some(v) if v >= 2.0 => (Some(1), "PCIe 1.0 (2.5 GT/s)".to_string()),
        _ => (None, speed.to_string()),
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const TB: f64 = 1_000_000_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else {
        format!("{:.0} GB", b / GB)
    }
}
