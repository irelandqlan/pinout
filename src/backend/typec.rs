use crate::backend::hwids::svid_name;
use crate::backend::model::{
    PowerDeliveryPdo, TypeCAltMode, TypeCCable, TypeCPartner, TypeCPort, UsbPowerSupply,
};
use crate::backend::sysfs::{collect_raw_sysfs, read_attr, read_u32};
use std::fs;
use std::path::Path;

const TYPEC_ROOT: &str = "/sys/class/typec";
const POWER_SUPPLY_ROOT: &str = "/sys/class/power_supply";

pub fn scan_typec_ports() -> Vec<TypeCPort> {
    scan_typec_ports_from(Path::new(TYPEC_ROOT), Path::new(POWER_SUPPLY_ROOT))
}

pub fn scan_typec_ports_from(typec_root: &Path, power_supply_root: &Path) -> Vec<TypeCPort> {
    let Ok(entries) = fs::read_dir(typec_root) else {
        return Vec::new();
    };

    let supplies = scan_usb_power_supplies(power_supply_root);
    let mut ports = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Match top-level ports like "port0", "port1" (skip "port0-partner", "port0-cable", etc.)
        if !name.starts_with("port") || name.contains('-') {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let partner_path = typec_root.join(format!("{name}-partner"));
        let partner = if partner_path.is_dir() {
            Some(read_partner(&partner_path, &format!("{name}-partner")))
        } else {
            None
        };

        let cable_path = typec_root.join(format!("{name}-cable"));
        let cable = if cable_path.is_dir() {
            Some(read_cable(&cable_path, &format!("{name}-cable"), typec_root, &name))
        } else {
            None
        };

        let alt_modes = read_alt_modes(&path);

        // Try matching a ucsi-source-psy / tcpm-source-psy power supply to this port
        let port_idx = name.trim_start_matches("port");
        let power_supply = supplies
            .iter()
            .find(|ps| {
                ps.name.contains(&format!("usbc{port_idx}"))
                    || ps.name.ends_with(&format!("-{port_idx}"))
                    || ps.name.ends_with(&format!("port{port_idx}"))
                    || (port_idx == "0" && supplies.len() == 1)
            })
            .cloned();

        ports.push(TypeCPort {
            name,
            sysfs_path: path.to_string_lossy().to_string(),
            data_role: read_attr(&path, "data_role"),
            power_role: read_attr(&path, "power_role"),
            power_operation_mode: read_attr(&path, "power_operation_mode"),
            orientation: read_attr(&path, "orientation"),
            preferred_role: read_attr(&path, "preferred_role"),
            vconn_source: read_attr(&path, "vconn_source"),
            usb_typec_revision: read_attr(&path, "usb_typec_revision"),
            usb_power_delivery_revision: read_attr(&path, "usb_power_delivery_revision"),
            port_type: read_attr(&path, "port_type"),
            partner,
            cable,
            power_supply,
            alt_modes,
            raw_sysfs: collect_raw_sysfs(&path),
        });
    }

    ports.sort_by(|a, b| a.name.cmp(&b.name));
    ports
}

fn read_partner(dir: &Path, name: &str) -> TypeCPartner {
    let supports_usb_power_delivery =
        read_attr(dir, "supports_usb_power_delivery").as_deref() == Some("yes")
            || read_attr(dir, "supports_usb_power_delivery").as_deref() == Some("1");

    let identity_dir = dir.join("identity");
    let id_header_vdo = read_attr(&identity_dir, "id_header");
    let cert_stat_vdo = read_attr(&identity_dir, "cert_stat");
    let product_vdo = read_attr(&identity_dir, "product");

    let pd_dir = dir.join("usb_power_delivery");
    let pd_source_pdos = read_pdos(&pd_dir.join("source-capabilities"));
    let pd_sink_pdos = read_pdos(&pd_dir.join("sink-capabilities"));

    TypeCPartner {
        name: name.to_string(),
        supports_usb_power_delivery,
        usb_power_delivery_revision: read_attr(dir, "usb_power_delivery_revision"),
        accessory_mode: read_attr(dir, "accessory_mode"),
        id_header_vdo,
        cert_stat_vdo,
        product_vdo,
        pd_source_pdos,
        pd_sink_pdos,
        alt_modes: read_alt_modes(dir),
    }
}

fn read_cable(dir: &Path, name: &str, typec_root: &Path, port_name: &str) -> TypeCCable {
    let cable_type = read_attr(dir, "type");
    let plug_type = read_attr(dir, "plug_type");
    let usb_power_delivery_revision = read_attr(dir, "usb_power_delivery_revision");

    let identity_dir = dir.join("identity");
    let id_header_vdo = read_attr(&identity_dir, "id_header");
    let product_vdo = read_attr(&identity_dir, "product");
    let product_type_vdo1 = read_attr(&identity_dir, "product_type_vdo1");
    let product_type_vdo2 = read_attr(&identity_dir, "product_type_vdo2");

    let (decoded_speed, decoded_current, decoded_epr) =
        decode_cable_vdo(product_type_vdo1.as_deref(), cable_type.as_deref());

    let mut plugs = Vec::new();
    for idx in 0..=1 {
        let plug_name = format!("{port_name}-plug{idx}");
        if typec_root.join(&plug_name).is_dir() {
            plugs.push(plug_name);
        }
    }

    TypeCCable {
        name: name.to_string(),
        cable_type,
        plug_type,
        usb_power_delivery_revision,
        id_header_vdo,
        product_vdo,
        product_type_vdo1,
        product_type_vdo2,
        decoded_speed,
        decoded_current,
        decoded_epr,
        plugs,
        alt_modes: read_alt_modes(dir),
    }
}

/// Decode USB PD 3.0/3.1 Passive/Active Cable VDO1 bits for speed rating, current rating, and EPR.
pub fn decode_cable_vdo(
    vdo1_hex: Option<&str>,
    _cable_type: Option<&str>,
) -> (Option<String>, Option<String>, Option<bool>) {
    let Some(raw) = vdo1_hex else {
        return (None, None, None);
    };
    let cleaned = raw.trim().trim_start_matches("0x").trim_start_matches("0X");
    let Ok(vdo) = u32::from_str_radix(cleaned, 16) else {
        return (None, None, None);
    };
    if vdo == 0 {
        return (None, None, None);
    }

    // Bits 2..0: USB Highest Speed (PD 3.0/3.1)
    let speed = match vdo & 0x7 {
        0 => "USB 2.0 only (480 Mbps)",
        1 => "USB 3.2 Gen 1 (5 Gbps)",
        2 => "USB 3.2 / USB4 Gen 2 (10 / 20 Gbps)",
        3 => "USB4 Gen 3 (20 / 40 Gbps)",
        4 => "USB4 Gen 4 (80 Gbps)",
        _ => "Unknown speed rating",
    }
    .to_string();

    // Bits 6..5: VBUS Current Handling Capability
    let current = match (vdo >> 5) & 0x3 {
        1 => "3 A (up to 60W @ 20V)",
        2 => "5 A (up to 100W @ 20V / 240W EPR)",
        _ => "Standard / Unspecified",
    }
    .to_string();

    // Bit 17: EPR Mode Capable (PD 3.1)
    let epr = (vdo & (1 << 17)) != 0;

    (Some(speed), Some(current), Some(epr))
}

fn read_pdos(dir: &Path) -> Vec<PowerDeliveryPdo> {
    let mut pdos = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return pdos;
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        // e.g. "1:fixed_supply", "2:programmable_supply"
        let (index, pdo_type) = match name.split_once(':') {
            Some((i, t)) => (i.to_string(), t.to_string()),
            None => (name.clone(), "unknown".to_string()),
        };

        let voltage_mv = read_u32(&path, "voltage");
        let max_voltage_mv = read_u32(&path, "maximum_voltage");
        let min_voltage_mv = read_u32(&path, "minimum_voltage");
        let max_current_ma = read_u32(&path, "maximum_current")
            .or_else(|| read_u32(&path, "operational_current"));
        let max_power_mw = read_u32(&path, "maximum_power").or_else(|| {
            let v = voltage_mv.or(max_voltage_mv)?;
            let c = max_current_ma?;
            Some((v as u64 * c as u64 / 1000) as u32)
        });

        let summary = match pdo_type.as_str() {
            "fixed_supply" => format!(
                "Fixed {:.1}V @ {:.2}A ({:.1}W)",
                voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_current_ma.unwrap_or(0) as f64 / 1000.0,
                max_power_mw.unwrap_or(0) as f64 / 1000.0,
            ),
            "programmable_supply" => format!(
                "PPS {:.1}–{:.1}V @ {:.2}A",
                min_voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_current_ma.unwrap_or(0) as f64 / 1000.0,
            ),
            "variable_supply" => format!(
                "Variable {:.1}–{:.1}V @ {:.2}A",
                min_voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_current_ma.unwrap_or(0) as f64 / 1000.0,
            ),
            "battery" => format!(
                "Battery {:.1}–{:.1}V ({:.1}W)",
                min_voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_voltage_mv.unwrap_or(0) as f64 / 1000.0,
                max_power_mw.unwrap_or(0) as f64 / 1000.0,
            ),
            _ => format!("{pdo_type}"),
        };

        pdos.push(PowerDeliveryPdo {
            index,
            pdo_type,
            voltage_mv,
            max_voltage_mv,
            min_voltage_mv,
            max_current_ma,
            max_power_mw,
            summary,
        });
    }

    pdos.sort_by_key(|p| p.index.parse::<u32>().unwrap_or(99));
    pdos
}

fn read_alt_modes(dir: &Path) -> Vec<TypeCAltMode> {
    let mut modes = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return modes;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(svid) = read_attr(&path, "svid") {
            let active = read_attr(&path, "active").map(|s| s == "yes" || s == "1");
            modes.push(TypeCAltMode {
                name,
                svid_name: svid_name(&svid),
                svid,
                mode: read_attr(&path, "mode"),
                vdo: read_attr(&path, "vdo"),
                active,
                description: read_attr(&path, "description"),
            });
        }
    }
    modes.sort_by(|a, b| a.name.cmp(&b.name));
    modes
}

fn scan_usb_power_supplies(root: &Path) -> Vec<UsbPowerSupply> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let ps_type = read_attr(&path, "type").unwrap_or_default();
        if !ps_type.eq_ignore_ascii_case("USB")
            && !name.contains("ucsi")
            && !name.contains("tcpm")
            && !name.contains("usbc")
        {
            continue;
        }

        let online = read_attr(&path, "online").map(|s| s == "1");
        let voltage_now_mv = read_u32(&path, "voltage_now").map(|uv| uv as f64 / 1000.0);
        let current_now_ma = read_u32(&path, "current_now").map(|ua| ua as f64 / 1000.0);
        let power_now_w = read_u32(&path, "power_now")
            .map(|uw| uw as f64 / 1_000_000.0)
            .or_else(|| match (voltage_now_mv, current_now_ma) {
                (Some(v), Some(c)) => Some((v * c) / 1_000_000.0),
                _ => None,
            });
        let voltage_max_mv = read_u32(&path, "voltage_max").map(|uv| uv as f64 / 1000.0);
        let current_max_ma = read_u32(&path, "current_max").map(|ua| ua as f64 / 1000.0);

        out.push(UsbPowerSupply {
            name,
            online,
            status: read_attr(&path, "status"),
            usb_type: read_attr(&path, "usb_type"),
            voltage_now_mv,
            current_now_ma,
            power_now_w,
            voltage_max_mv,
            current_max_ma,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}
