use crate::backend::model::{DiagnosticSeverity, SystemSnapshot, UsbDevice, plural};
use crate::backend::ports::{format_bytes, pcie_speed_to_gen};

pub fn snapshot_to_json(snapshot: &SystemSnapshot) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(snapshot)
}

pub fn snapshot_to_markdown(snapshot: &SystemSnapshot) -> String {
    let summary = snapshot.summary();
    let mut md = String::new();

    md.push_str("# Pinout — System Port & Device Report\n\n");
    md.push_str(&format!(
        "Captured: {}\n\n",
        snapshot.captured_at.format("%Y-%m-%d %H:%M:%S")
    ));

    md.push_str("## Summary\n\n");
    md.push_str(&format!(
        "- **USB**: {} {}, {} connected {}, {} occupied / {} empty {}, {} mA total requested power\n",
        summary.usb_controllers,
        plural(summary.usb_controllers, "controller", "controllers"),
        summary.usb_devices_connected,
        plural(summary.usb_devices_connected, "device", "devices"),
        summary.usb_ports_occupied,
        summary.usb_ports_empty,
        plural(summary.usb_ports_empty, "port", "ports"),
        summary.total_usb_power_ma
    ));
    md.push_str(&format!(
        "- **USB-C / PD**: {} {} ({} connected)\n",
        summary.typec_ports,
        plural(summary.typec_ports, "reported port", "reported ports"),
        summary.typec_connected
    ));
    md.push_str(&format!(
        "- **Thunderbolt / USB4**: {} {}\n",
        summary.thunderbolt_devices,
        plural(summary.thunderbolt_devices, "controller/device", "controllers/devices")
    ));
    md.push_str(&format!(
        "- **Displays**: {} connected / {} empty ({} total outputs)\n",
        summary.display_connected, summary.display_empty, summary.display_total
    ));
    md.push_str(&format!(
        "- **Network**: {} connected / {} hardware {}\n",
        summary.network_connected,
        summary.network_total,
        plural(summary.network_total, "adapter", "adapters")
    ));
    md.push_str(&format!(
        "- **Audio Jacks**: {} physical {} ({} plugged in)\n",
        summary.audio_jacks_total,
        plural(summary.audio_jacks_total, "jack", "jacks"),
        summary.audio_jacks_plugged
    ));
    md.push_str(&format!(
        "- **Storage Ports**: {} / {} SATA connected • {} NVMe {}\n",
        summary.sata_connected,
        summary.sata_total,
        summary.nvme_count,
        plural(summary.nvme_count, "slot", "slots")
    ));
    md.push_str(&format!(
        "- **Diagnostics**: {} critical, {} warning, {} info\n\n",
        summary.critical_count, summary.warning_count, summary.info_count
    ));

    if !snapshot.diagnostics.is_empty() {
        md.push_str("## Diagnostics\n\n");
        for d in &snapshot.diagnostics {
            let tag = match d.severity {
                DiagnosticSeverity::Critical => "CRITICAL",
                DiagnosticSeverity::Warning => "WARNING",
                DiagnosticSeverity::Info => "INFO",
            };
            md.push_str(&format!(
                "- **[{tag}] ({}) {}**: {} *Tip: {}*\n",
                d.category, d.title, d.detail, d.recommendation
            ));
        }
        md.push('\n');
    }

    md.push_str("## USB Physical Ports\n\n");
    for ctrl in &snapshot.usb_controllers {
        md.push_str(&format!(
            "### {} (`{}` • {})\n\n",
            ctrl.name, ctrl.pci_address, ctrl.controller_type
        ));
        for phys in &ctrl.physical_ports {
            if phys.connect_type == "not used" && phys.device.is_none() {
                continue;
            }
            if let Some(dev) = &phys.device {
                md.push_str(&format!(
                    "- **{}** [{} • socket max {}]:\n",
                    phys.display_label,
                    phys.id,
                    phys.max_speed_tier.short_badge()
                ));
                write_usb_md(dev, 1, &mut md);
            } else {
                md.push_str(&format!(
                    "- *Empty* — **{}** (`{}` • {} • up to {})\n",
                    phys.display_label,
                    phys.id,
                    phys.connect_type,
                    phys.max_speed_tier.short_badge()
                ));
            }
        }
        md.push('\n');
    }

    if !snapshot.typec_ports.is_empty() {
        md.push_str("## USB-C & Power Delivery\n\n");
        for p in &snapshot.typec_ports {
            md.push_str(&format!(
                "- **{}**: Power Role `{}`, Data Role `{}`, Mode `{}`\n",
                p.name,
                p.power_role.as_deref().unwrap_or("-"),
                p.data_role.as_deref().unwrap_or("-"),
                p.power_operation_mode.as_deref().unwrap_or("-"),
            ));
            if let Some(c) = &p.cable {
                md.push_str(&format!(
                    "  - Cable: {} / {} (Speed: {}, Current: {})\n",
                    c.cable_type.as_deref().unwrap_or("?"),
                    c.plug_type.as_deref().unwrap_or("?"),
                    c.decoded_speed.as_deref().unwrap_or("unknown"),
                    c.decoded_current.as_deref().unwrap_or("unknown"),
                ));
            }
        }
        md.push('\n');
    }

    md.push_str("## Display Outputs\n\n");
    for d in &snapshot.display_ports {
        if d.connected {
            let mon = d
                .edid
                .as_ref()
                .map(|e| {
                    format!(
                        "{} {}",
                        e.manufacturer_name,
                        e.model_name.as_deref().unwrap_or("Monitor")
                    )
                })
                .unwrap_or_else(|| "Connected Display".to_string());
            let mode = d
                .edid
                .as_ref()
                .and_then(|e| e.preferred_mode.as_ref())
                .map(|m| format!("{}x{} @ {:.1} Hz", m.width, m.height, m.refresh_hz))
                .or_else(|| d.modes.first().cloned())
                .unwrap_or_else(|| "Unknown mode".to_string());
            md.push_str(&format!(
                "- **{}** (`{}` • {}): **Connected** — {} ({})\n",
                d.connector_name, d.card_name, d.connector_type, mon, mode
            ));
        } else {
            md.push_str(&format!(
                "- **{}** (`{}` • {}): *Empty / Unplugged*\n",
                d.connector_name, d.card_name, d.connector_type
            ));
        }
    }

    if !snapshot.network_ports.is_empty() {
        md.push_str("\n## Network Ports\n\n");
        for n in &snapshot.network_ports {
            let status = if n.connected { "Connected" } else { "Disconnected" };
            let spd = n
                .speed_mbps
                .map(|s| format!(" • {s} Mbps"))
                .unwrap_or_default();
            md.push_str(&format!(
                "- **{}** ({}): **{status}**{spd}\n",
                n.interface_name, n.kind_label
            ));
        }
    }

    if !snapshot.audio_jacks.is_empty() {
        md.push_str("\n## Audio Jacks\n\n");
        for j in &snapshot.audio_jacks {
            let state = match (j.phantom, j.plugged_in) {
                (true, _) => "No plug sense",
                (_, Some(true)) => "Plugged in",
                (_, Some(false)) => "Empty",
                (_, None) => "Unknown",
            };
            md.push_str(&format!(
                "- **{}** ({} • {}): {state}\n",
                j.label, j.location, j.connector
            ));
        }
    }

    if !snapshot.nvme_slots.is_empty() {
        md.push_str("\n## M.2 / NVMe Slots\n\n");
        for n in &snapshot.nvme_slots {
            let cap = n
                .capacity_bytes
                .map(|b| format!(" ({})", format_bytes(b)))
                .unwrap_or_default();
            let cur = n
                .current_link_speed
                .as_deref()
                .map(|s| pcie_speed_to_gen(s).1)
                .unwrap_or_else(|| "Unknown".to_string());
            let w = n
                .current_link_width
                .map(|x| format!(" ×{x}"))
                .unwrap_or_default();
            let topo = if n.is_cpu_direct {
                "CPU-Direct"
            } else {
                "Via Chipset"
            };
            let path_max = n
                .path_max_link_speed
                .as_deref()
                .map(|s| format!(" • Path max: {}", pcie_speed_to_gen(s).1))
                .unwrap_or_default();
            md.push_str(&format!(
                "- **{}**: {}{cap} — {cur}{w} ({topo}{path_max})\n",
                n.name, n.model
            ));
        }
    }

    if !snapshot.sata_ports.is_empty() {
        md.push_str("\n## SATA Ports\n\n");
        for s in &snapshot.sata_ports {
            if s.connected {
                let model = s.model.as_deref().unwrap_or("SATA Drive");
                let cap = s
                    .capacity_bytes
                    .map(|b| format!(" ({})", format_bytes(b)))
                    .unwrap_or_default();
                let spd = s.link_speed.as_deref().unwrap_or("Connected");
                md.push_str(&format!("- **{}**: {model}{cap} — {spd}\n", s.id));
            } else {
                md.push_str(&format!("- **{}**: *Empty*\n", s.id));
            }
        }
    }

    md
}

fn write_usb_md(dev: &UsbDevice, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    out.push_str(&format!(
        "{pad}- **{}** (`{}` • `{}:{}` • {} • {})\n",
        dev.display_name(),
        dev.sys_name,
        dev.vendor_id,
        dev.product_id,
        dev.speed_label,
        dev.max_power_ma
            .map(|m| format!("{m} mA"))
            .unwrap_or_else(|| "0 mA".to_string())
    ));
    for port in &dev.ports {
        let port_pad = "  ".repeat(indent + 1);
        if let Some(child) = &port.device {
            write_usb_md(child, indent + 1, out);
        } else {
            let loc = port
                .physical_location
                .as_ref()
                .map(|l| format!(" • {}", l.describe()))
                .unwrap_or_default();
            out.push_str(&format!(
                "{port_pad}- *Empty Port* `{}` ({}{loc})\n",
                port.id, port.connect_type
            ));
        }
    }
}
