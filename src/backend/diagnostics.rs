use crate::backend::model::{
    Diagnostic, DiagnosticSeverity, NetworkPort, NvmeSlot, SataPort, SystemSnapshot,
    ThunderboltDevice, TypeCPort, UsbDevice,
};
use crate::backend::ports::pcie_speed_to_gen;

/// Inspect a `SystemSnapshot` and produce actionable diagnostics for bottlenecks, cables, power, and drivers.
pub fn analyze_snapshot(snapshot: &SystemSnapshot) -> Vec<Diagnostic> {
    let mut diags = Vec::new();

    for ctrl in &snapshot.usb_controllers {
        if !ctrl.root_hubs.is_empty() {
            for hub in &ctrl.root_hubs {
                analyze_usb_tree(hub, None, &mut diags);
            }
        } else {
            for phys in &ctrl.physical_ports {
                if let Some(dev) = &phys.device {
                    analyze_usb_tree(dev, phys.max_speed_mbps, &mut diags);
                }
            }
        }
    }

    for port in &snapshot.typec_ports {
        analyze_typec_port(port, &mut diags);
    }

    for tb in &snapshot.thunderbolt_devices {
        analyze_thunderbolt(tb, &mut diags);
    }

    for net in &snapshot.network_ports {
        analyze_network(net, &mut diags);
    }

    for nvme in &snapshot.nvme_slots {
        analyze_nvme(nvme, &mut diags);
    }

    for sata in &snapshot.sata_ports {
        analyze_sata(sata, &mut diags);
    }

    diags.sort_by(|a, b| a.severity.cmp(&b.severity).then(a.category.cmp(&b.category)));
    diags
}

fn analyze_usb_tree(dev: &UsbDevice, parent_hub_speed: Option<u32>, out: &mut Vec<Diagnostic>) {
    if !dev.is_root_hub {
        let name = dev.display_name();

        // 1. USB 3.x capable device running at USB 2.0 (480 Mbps) or slower!
        let negotiated = dev.speed_mbps.unwrap_or(0);
        let capable_ss = dev.bos_supports_ss
            || dev.bos_supports_ss_plus
            || dev.bos_max_speed_mbps.unwrap_or(0) >= 5000
            || dev
                .usb_version
                .as_deref()
                .map(|v| v.trim().starts_with("3."))
                .unwrap_or(false);

        if capable_ss && negotiated > 0 && negotiated <= 480 {
            let max_str = match dev.bos_max_speed_mbps {
                Some(m) if m >= 10000 => "10+ Gbps (USB 3.2 Gen 2)".to_string(),
                Some(m) if m >= 5000 => "5 Gbps (USB 3.2 Gen 1)".to_string(),
                _ => "SuperSpeed (5+ Gbps)".to_string(),
            };
            let reason = if parent_hub_speed.unwrap_or(0) <= 480 {
                "It is connected to a USB 2.0 hub/port, OR using a USB 2.0 / charge-only cable."
            } else {
                "It is likely connected through a USB 2.0 / charge-only cable or degraded port."
            };
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Warning,
                category: "Speed".to_string(),
                target_id: dev.sys_name.clone(),
                title: format!("{name} is bottlenecked at {} Mbps", negotiated),
                detail: format!(
                    "This device advertises {max_str} capability, but is currently linked at {}. {reason}",
                    dev.speed_label
                ),
                recommendation: "Try a SuperSpeed USB 3.x port and a certified USB 3.x data cable."
                    .to_string(),
            });
        }

        // 2. SuperSpeedPlus (10G+) device running at 5G
        if dev.bos_supports_ss_plus && negotiated == 5000 {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Info,
                category: "Speed".to_string(),
                target_id: dev.sys_name.clone(),
                title: format!("{name} running at 5 Gbps (supports 10+ Gbps)"),
                detail: "Device supports SuperSpeedPlus (10 Gbps+), but is negotiated at 5 Gbps."
                    .to_string(),
                recommendation: "Use a USB 3.2 Gen 2 (10 Gbps) port and cable for full speed."
                    .to_string(),
            });
        }

        // 3. Unauthorized USB device
        if dev.authorized == Some(false) {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Critical,
                category: "Security".to_string(),
                target_id: dev.sys_name.clone(),
                title: format!("{name} is not authorized"),
                detail: "The kernel has not authorized this USB device (possibly blocked by USBGuard or security policy).".to_string(),
                recommendation: "Authorize the device in USBGuard or system security settings if trusted.".to_string(),
            });
        }

        // 4. Unbound interfaces (excluding vendor-specific/DFU/hubs where unbound can be normal)
        let unbound: Vec<&str> = dev
            .interfaces
            .iter()
            .filter(|i| i.driver.is_none() && i.interface_class != 0xfe && i.interface_class != 0xff)
            .map(|i| i.class_name.as_str())
            .collect();
        if !unbound.is_empty() && !dev.is_hub {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Info,
                category: "Driver".to_string(),
                target_id: dev.sys_name.clone(),
                title: format!("{name} has unbound interface(s)"),
                detail: format!(
                    "No kernel driver is bound to: {}.",
                    unbound.join(", ")
                ),
                recommendation: "This may be normal for userspace (libusb) devices, or may indicate a missing kernel module.".to_string(),
            });
        }
    }

    // 5. External bus-powered hub power budget check
    if dev.is_hub && !dev.is_root_hub && !dev.self_powered {
        let children_ma: u32 = dev
            .ports
            .iter()
            .filter_map(|p| p.device.as_ref())
            .map(|d| d.max_power_ma.unwrap_or(0))
            .sum();
        let hub_ma = dev.max_power_ma.unwrap_or(100);
        let total_ma = children_ma + hub_ma;
        let limit_ma = if dev.speed_mbps.unwrap_or(0) >= 5000 {
            900
        } else {
            500
        };
        if total_ma > limit_ma {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Warning,
                category: "Power".to_string(),
                target_id: dev.sys_name.clone(),
                title: format!(
                    "Bus-powered hub '{}' over power budget ({total_ma} mA / {limit_ma} mA)",
                    dev.display_name()
                ),
                detail: format!(
                    "Combined requested current of hub ({hub_ma} mA) and downstream devices ({children_ma} mA) exceeds the {limit_ma} mA bus limit."
                ),
                recommendation: "Connect external power to this hub or move high-draw devices directly to host ports.".to_string(),
            });
        }
    }

    // 6. Port over-current events & recurse
    for port in &dev.ports {
        if let Some(oc) = port.over_current_count {
            if oc > 0 {
                out.push(Diagnostic {
                    severity: DiagnosticSeverity::Critical,
                    category: "Power".to_string(),
                    target_id: port.id.clone(),
                    title: format!("Over-current detected on port {} ({oc}x)", port.id),
                    detail: "The USB controller recorded one or more over-current fault conditions on this physical port.".to_string(),
                    recommendation: "Unplug the device or cable immediately and check for shorts or excessive power draw.".to_string(),
                });
            }
        }
        if let Some(child) = &port.device {
            analyze_usb_tree(child, dev.speed_mbps, out);
        }
    }
}

fn analyze_typec_port(port: &TypeCPort, out: &mut Vec<Diagnostic>) {
    if let Some(cable) = &port.cable {
        if let Some(speed) = &cable.decoded_speed {
            if speed.contains("USB 2.0 only") && port.partner.is_some() {
                out.push(Diagnostic {
                    severity: DiagnosticSeverity::Info,
                    category: "Cable".to_string(),
                    target_id: port.name.clone(),
                    title: format!("USB-C {} uses a USB 2.0-only cable", port.name),
                    detail: "The cable E-Marker reports USB 2.0 (480 Mbps) maximum data speed — high-speed data and DisplayPort Alt Mode will not work over this cable.".to_string(),
                    recommendation: "Swap to a USB 3.2 / USB4 full-featured cable for high-speed data or video.".to_string(),
                });
            }
        }
    }
}

fn analyze_thunderbolt(tb: &ThunderboltDevice, out: &mut Vec<Diagnostic>) {
    if tb.is_domain {
        return;
    }
    if tb.authorized.as_deref() == Some("0") {
        out.push(Diagnostic {
            severity: DiagnosticSeverity::Warning,
            category: "Thunderbolt".to_string(),
            target_id: tb.sys_name.clone(),
            title: format!(
                "Thunderbolt device '{}' is not authorized",
                tb.device_name.as_deref().unwrap_or(&tb.sys_name)
            ),
            detail: "Thunderbolt security policy has not authorized this router for PCIe tunneling.".to_string(),
            recommendation: "Approve the device in GNOME Settings → Privacy → Thunderbolt or via `boltctl`.".to_string(),
        });
    }
}

fn analyze_network(net: &NetworkPort, out: &mut Vec<Diagnostic>) {
    if !net.is_wireless && net.connected {
        if let Some(spd) = net.speed_mbps {
            if spd > 0 && spd <= 100 {
                out.push(Diagnostic {
                    severity: DiagnosticSeverity::Warning,
                    category: "Network".to_string(),
                    target_id: net.interface_name.clone(),
                    title: format!("Ethernet {} linked at {} Mbps", net.interface_name, spd),
                    detail: "Wired Ethernet is linked at 10/100 Mbps instead of Gigabit (1000 Mbps) or faster. A damaged cable, Cat5 cable, or old switch port commonly causes this.".to_string(),
                    recommendation: "Try a Cat5e/Cat6 cable or check the switch/router port speed.".to_string(),
                });
            }
        }
    }
}

fn analyze_nvme(nvme: &NvmeSlot, out: &mut Vec<Diagnostic>) {
    let (Some(cur_spd), Some(max_spd)) = (&nvme.current_link_speed, &nvme.max_link_speed) else {
        return;
    };
    let (cur_gen, cur_label) = pcie_speed_to_gen(cur_spd);
    let (max_gen, max_label) = pcie_speed_to_gen(max_spd);
    let path_gen = nvme
        .path_max_link_speed
        .as_deref()
        .or(nvme.slot_max_link_speed.as_deref())
        .and_then(|s| pcie_speed_to_gen(s).0);

    if let (Some(c), Some(m)) = (cur_gen, max_gen) {
        if c < m {
            let reason = if path_gen == Some(c) {
                let via = if nvme.is_cpu_direct {
                    "direct CPU root port"
                } else {
                    "upstream chipset/root uplink"
                };
                match &nvme.path_bottleneck_pci {
                    Some(addr) => format!(
                        "The {via} ({addr}) caps at Gen {c}, so the drive is already running at the full speed of your CPU/motherboard path."
                    ),
                    None => format!(
                        "The {via} caps at Gen {c}, so the drive is already running at the full speed of your CPU/motherboard path."
                    ),
                }
            } else {
                "The upstream PCIe chain appears capable of a higher generation — check power saving or BIOS PCIe link speed settings.".to_string()
            };
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Info,
                category: "Storage".to_string(),
                target_id: nvme.name.clone(),
                title: format!(
                    "NVMe {} ({}) linked at Gen {c} (supports Gen {m})",
                    nvme.name, nvme.model
                ),
                detail: format!("Current link: {cur_label} • Drive max: {max_label}. {reason}"),
                recommendation: if path_gen == Some(c) {
                    "Upgrade the CPU (if on a PCIe 3.0 APU) or use a higher-generation CPU-direct M.2 slot for full peak sequential throughput.".to_string()
                } else {
                    "Check BIOS PCIe generation settings for this M.2 slot.".to_string()
                },
            });
        }
    }

    if let (Some(cw), Some(mw)) = (nvme.current_link_width, nvme.max_link_width) {
        if cw < mw {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Warning,
                category: "Storage".to_string(),
                target_id: nvme.name.clone(),
                title: format!(
                    "NVMe {} running at ×{cw} width (supports ×{mw})",
                    nvme.name
                ),
                detail: format!(
                    "{} is using fewer PCIe lanes than it supports (×{cw} vs ×{mw}).",
                    nvme.model
                ),
                recommendation: "Check if this M.2 slot shares lanes with SATA/PCIe devices or only provides ×2 lanes.".to_string(),
            });
        }
    }
}

fn analyze_sata(sata: &SataPort, out: &mut Vec<Diagnostic>) {
    if !sata.connected {
        return;
    }
    if let Some(spd) = &sata.link_speed {
        if spd.starts_with("1.5") {
            out.push(Diagnostic {
                severity: DiagnosticSeverity::Info,
                category: "Storage".to_string(),
                target_id: sata.id.clone(),
                title: format!("SATA port {} linked at 1.5 Gbps", sata.id),
                detail: "This SATA device is running at SATA I (1.5 Gbps) speed, which may limit SSD throughput.".to_string(),
                recommendation: "Check the SATA cable or drive capability if this is an SSD.".to_string(),
            });
        }
    }
}
