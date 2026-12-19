use crate::backend::hwids::{pnp_manufacturer_name, HwIds};
use crate::backend::model::{DisplayPort, EdidInfo, EdidTiming};
use crate::backend::sysfs::{read_attr, read_u32};
use std::fs;
use std::path::Path;

const DRM_ROOT: &str = "/sys/class/drm";

pub fn scan_display_ports() -> Vec<DisplayPort> {
    scan_display_ports_from(Path::new(DRM_ROOT))
}

pub fn scan_display_ports_from(drm_root: &Path) -> Vec<DisplayPort> {
    let Ok(entries) = fs::read_dir(drm_root) else {
        return Vec::new();
    };

    let mut ports = Vec::new();
    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        // Match connectors like "card1-DP-1", "card2-HDMI-A-2"
        let Some((card_name, connector_name)) = id.split_once('-') else {
            continue;
        };
        if !card_name.starts_with("card") {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let status = read_attr(&path, "status").unwrap_or_else(|| "unknown".to_string());
        let connected = status == "connected";
        let enabled = read_attr(&path, "enabled").as_deref() == Some("enabled");
        let dpms = read_attr(&path, "dpms").unwrap_or_else(|| "Unknown".to_string());
        let connector_id = read_u32(&path, "connector_id");

        let modes = fs::read_to_string(path.join("modes"))
            .map(|s| {
                let mut m: Vec<String> = s
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(String::from)
                    .collect();
                m.dedup();
                m
            })
            .unwrap_or_default();

        let edid = fs::read(path.join("edid"))
            .ok()
            .filter(|b| b.len() >= 128)
            .and_then(|b| parse_edid(&b));

        let (gpu_pci_address, gpu_name) = resolve_gpu_info(&path);

        let connector_type = classify_connector(connector_name);
        let connector_name = connector_name.to_string();
        let card_name = card_name.to_string();

        ports.push(DisplayPort {
            id,
            connector_type,
            connector_name,
            card_name,
            gpu_pci_address,
            gpu_name,
            sysfs_path: path.to_string_lossy().to_string(),
            connected,
            status,
            enabled,
            dpms,
            connector_id,
            modes,
            edid,
        });
    }

    ports.sort_by(|a, b| a.card_name.cmp(&b.card_name).then(a.connector_name.cmp(&b.connector_name)));
    ports
}

fn classify_connector(name: &str) -> String {
    if name.starts_with("eDP") {
        "Embedded DisplayPort (eDP)".to_string()
    } else if name.starts_with("DP") {
        "DisplayPort".to_string()
    } else if name.starts_with("HDMI") {
        "HDMI".to_string()
    } else if name.starts_with("DVI") {
        "DVI".to_string()
    } else if name.starts_with("VGA") {
        "VGA".to_string()
    } else if name.starts_with("LVDS") {
        "LVDS".to_string()
    } else if name.starts_with("DSI") {
        "MIPI DSI".to_string()
    } else {
        name.to_string()
    }
}

fn resolve_gpu_info(connector_path: &Path) -> (Option<String>, Option<String>) {
    let Ok(canon) = fs::canonicalize(connector_path) else {
        return (None, None);
    };
    // Path typically looks like: .../0000:01:00.0/drm/card2/card2-DP-2
    let Some(pci_dir) = canon.parent().and_then(Path::parent).and_then(Path::parent) else {
        return (None, None);
    };
    let pci_addr = pci_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string());
    let vendor = read_attr(pci_dir, "vendor");
    let device = read_attr(pci_dir, "device");
    let ids = HwIds::global();
    let gpu_name = match (vendor.as_deref(), device.as_deref()) {
        (Some(v), Some(d)) => {
            let vn = ids.pci_vendor(v);
            let dn = ids.pci_device(v, d);
            match (vn, dn) {
                (Some(vn), Some(dn)) => Some(format!("{vn} {dn}")),
                (None, Some(dn)) => Some(dn.to_string()),
                (Some(vn), None) => Some(vn.to_string()),
                _ => None,
            }
        }
        _ => None,
    };
    (pci_addr, gpu_name)
}

/// Pure-Rust EDID 1.3/1.4 + CTA-861 extension parser.
pub fn parse_edid(data: &[u8]) -> Option<EdidInfo> {
    if data.len() < 128 {
        return None;
    }
    // Check 8-byte EDID header: 00 FF FF FF FF FF FF 00
    if data[0..8] != [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00] {
        return None;
    }

    // Manufacturer PnP ID (bytes 8..10, 3x 5-bit letters A=1..Z=26)
    let mfg_raw = u16::from_be_bytes([data[8], data[9]]);
    let c1 = (((mfg_raw >> 10) & 0x1f) as u8).saturating_add(b'A' - 1) as char;
    let c2 = (((mfg_raw >> 5) & 0x1f) as u8).saturating_add(b'A' - 1) as char;
    let c3 = ((mfg_raw & 0x1f) as u8).saturating_add(b'A' - 1) as char;
    let manufacturer_pnp = format!("{c1}{c2}{c3}");
    let manufacturer_name = pnp_manufacturer_name(&manufacturer_pnp);

    let product_code = u16::from_le_bytes([data[10], data[11]]);
    let numeric_serial = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);

    let mfg_week = data[16];
    let mfg_year_raw = data[17];
    let manufacture_year = if mfg_year_raw > 0 {
        Some(1990u16 + mfg_year_raw as u16)
    } else {
        None
    };
    let manufacture_week = if (1..=54).contains(&mfg_week) {
        Some(mfg_week)
    } else {
        None
    };

    let edid_version = format!("{}.{}", data[18], data[19]);

    // Video input parameters (byte 20)
    let input_byte = data[20];
    let digital_input = (input_byte & 0x80) != 0;
    let (color_bit_depth, digital_interface) = if digital_input && data[18] == 1 && data[19] >= 4 {
        let bpc = match (input_byte >> 4) & 0x07 {
            1 => Some(6),
            2 => Some(8),
            3 => Some(10),
            4 => Some(12),
            5 => Some(14),
            6 => Some(16),
            _ => None,
        };
        let iface = match input_byte & 0x0f {
            1 => Some("DVI".to_string()),
            2 => Some("HDMI-a".to_string()),
            3 => Some("HDMI-b".to_string()),
            4 => Some("MDDI".to_string()),
            5 => Some("DisplayPort".to_string()),
            _ => None,
        };
        (bpc, iface)
    } else {
        (None, None)
    };

    let width_cm = if data[21] > 0 && data[22] > 0 {
        Some(data[21])
    } else {
        None
    };
    let height_cm = if data[21] > 0 && data[22] > 0 {
        Some(data[22])
    } else {
        None
    };

    // Parse 4 x 18-byte descriptor blocks (bytes 54..126)
    let mut model_name: Option<String> = None;
    let mut serial_str: Option<String> = None;
    let mut preferred_mode: Option<EdidTiming> = None;
    let mut width_mm: Option<u16> = None;
    let mut height_mm: Option<u16> = None;

    for idx in 0..4 {
        let base = 54 + idx * 18;
        let blk = &data[base..base + 18];
        let pixel_clock_10khz = u16::from_le_bytes([blk[0], blk[1]]);
        if pixel_clock_10khz != 0 {
            // Detailed Timing Descriptor
            if preferred_mode.is_none() {
                let h_active = blk[2] as u16 | (((blk[4] as u16) & 0xf0) << 4);
                let h_blank = blk[3] as u16 | (((blk[4] as u16) & 0x0f) << 8);
                let v_active = blk[5] as u16 | (((blk[7] as u16) & 0xf0) << 4);
                let v_blank = blk[6] as u16 | (((blk[7] as u16) & 0x0f) << 8);
                let h_mm = blk[12] as u16 | (((blk[14] as u16) & 0xf0) << 4);
                let v_mm = blk[13] as u16 | (((blk[14] as u16) & 0x0f) << 8);
                let interlaced = (blk[17] & 0x80) != 0;

                if h_mm > 0 && v_mm > 0 {
                    width_mm = Some(h_mm);
                    height_mm = Some(v_mm);
                }

                let h_total = (h_active as u32) + (h_blank as u32);
                let v_total = (v_active as u32) + (v_blank as u32);
                let pixel_clock_hz = (pixel_clock_10khz as f64) * 10_000.0;
                let refresh_hz = if h_total > 0 && v_total > 0 {
                    pixel_clock_hz / (h_total as f64 * v_total as f64)
                } else {
                    0.0
                };

                preferred_mode = Some(EdidTiming {
                    width: h_active,
                    height: v_active,
                    refresh_hz,
                    pixel_clock_mhz: pixel_clock_hz / 1_000_000.0,
                    interlaced,
                });
            }
        } else if blk[2] == 0 {
            let tag = blk[3];
            let text = parse_edid_string(&blk[5..18]);
            match tag {
                0xFC if !text.is_empty() => model_name = Some(text),
                0xFF if !text.is_empty() => serial_str = Some(text),
                _ => {}
            }
        }
    }

    let serial_number = serial_str.or_else(|| {
        if numeric_serial != 0 {
            Some(format!("{numeric_serial}"))
        } else {
            None
        }
    });

    let diagonal_inches = match (width_mm, height_mm) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            Some(((w as f64).hypot(h as f64)) / 25.4)
        }
        _ => match (width_cm, height_cm) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                Some(((w as f64).hypot(h as f64)) / 2.54)
            }
            _ => None,
        },
    };

    // Parse CTA-861 extension blocks if present
    let extension_blocks = data[126];
    let mut cta_audio_supported = false;
    let mut cta_hdr_supported = false;
    let mut cta_ycbcr444 = false;
    let mut cta_ycbcr422 = false;

    for ext_idx in 0..extension_blocks as usize {
        let offset = 128 * (ext_idx + 1);
        if offset + 128 > data.len() {
            break;
        }
        let ext = &data[offset..offset + 128];
        if ext[0] == 0x02 {
            // CTA-861 extension
            let flags = ext[3];
            cta_audio_supported |= (flags & 0x40) != 0;
            cta_ycbcr444 |= (flags & 0x20) != 0;
            cta_ycbcr422 |= (flags & 0x10) != 0;

            let dtd_offset = ext[2] as usize;
            if dtd_offset > 4 && dtd_offset <= 127 {
                let mut p = 4;
                while p < dtd_offset {
                    let hdr = ext[p];
                    let tag = (hdr >> 5) & 0x07;
                    let len = (hdr & 0x1f) as usize;
                    if p + 1 + len > dtd_offset {
                        break;
                    }
                    // Extended tag 0x07, sub-tag 0x06 = HDR Static Metadata Data Block
                    if tag == 7 && len >= 1 && ext[p + 1] == 0x06 {
                        cta_hdr_supported = true;
                    }
                    p += 1 + len;
                }
            }
        }
    }

    Some(EdidInfo {
        raw_size: data.len(),
        manufacturer_pnp,
        manufacturer_name,
        product_code,
        serial_number,
        model_name,
        manufacture_year,
        manufacture_week,
        edid_version,
        digital_input,
        color_bit_depth,
        digital_interface,
        width_cm,
        height_cm,
        width_mm,
        height_mm,
        diagonal_inches,
        preferred_mode,
        extension_blocks,
        cta_audio_supported,
        cta_hdr_supported,
        cta_ycbcr444,
        cta_ycbcr422,
    })
}

fn parse_edid_string(bytes: &[u8]) -> String {
    let mut s = String::new();
    for &b in bytes {
        if b == 0x0a || b == 0x00 {
            break;
        }
        if b.is_ascii_graphic() || b == b' ' {
            s.push(b as char);
        }
    }
    s.trim().to_string()
}
