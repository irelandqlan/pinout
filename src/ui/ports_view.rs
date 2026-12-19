use crate::backend::model::{AudioJack, NetworkPort, NvmeSlot, SataPort, SystemSnapshot};
use crate::backend::ports::{format_bytes, pcie_speed_to_gen};
use crate::ui::helpers::{
    clear_box, esc, info_button, kv_row, kv_row_mono, pill_label, rename_port_button,
};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Image, Orientation, PolicyType, ScrolledWindow};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

pub struct PortsView {
    pub widget: ScrolledWindow,
    content: GtkBox,
    on_rename_port: Rc<dyn Fn(String, Option<String>)>,
}

impl PortsView {
    pub fn new(on_rename_port: impl Fn(String, Option<String>) + 'static) -> Self {
        let content = GtkBox::new(Orientation::Vertical, 20);
        content.set_margin_top(20);
        content.set_margin_bottom(24);
        content.set_margin_start(20);
        content.set_margin_end(20);

        let clamp = adw::Clamp::builder()
            .maximum_size(960)
            .tightening_threshold(600)
            .child(&content)
            .build();

        let widget = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .child(&clamp)
            .build();

        Self {
            widget,
            content,
            on_rename_port: Rc::new(on_rename_port),
        }
    }

    pub fn update(&self, snapshot: &SystemSnapshot) {
        clear_box(&self.content);

        if snapshot.network_ports.is_empty()
            && snapshot.audio_jacks.is_empty()
            && snapshot.nvme_slots.is_empty()
            && snapshot.sata_ports.is_empty()
        {
            let status = adw::StatusPage::builder()
                .icon_name("network-wired-disconnected-symbolic")
                .title("No Additional Hardware Ports Found")
                .description(
                    "Could not detect network adapters, HD-Audio jacks, NVMe slots, or SATA ports.",
                )
                .build();
            self.content.append(&status);
            return;
        }

        if !snapshot.network_ports.is_empty() {
            self.content
                .append(&build_network_group(&snapshot.network_ports, &self.on_rename_port));
        }
        if !snapshot.audio_jacks.is_empty() {
            self.content
                .append(&build_audio_group(&snapshot.audio_jacks));
        }
        if !snapshot.nvme_slots.is_empty() {
            self.content
                .append(&build_nvme_group(&snapshot.nvme_slots));
        }
        if !snapshot.sata_ports.is_empty() {
            self.content
                .append(&build_sata_group(&snapshot.sata_ports, &self.on_rename_port));
        }
    }
}

fn build_network_group(
    ports: &[NetworkPort],
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) -> adw::PreferencesGroup {
    let grp = adw::PreferencesGroup::builder()
        .title(esc("Network Ports & Adapters"))
        .description("Physical Ethernet (RJ45) ports and wireless adapters (excluding virtual/VPN interfaces)")
        .build();

    for net in ports {
        let speed_part = match (net.connected, net.speed_mbps) {
            (true, Some(spd)) if spd >= 1000 => format!("{} Gbps", spd as f64 / 1000.0),
            (true, Some(spd)) => format!("{spd} Mbps"),
            (true, None) => "Up".to_string(),
            (false, _) => "Disconnected".to_string(),
        };
        let title_text = net.nickname.as_deref().unwrap_or(&net.interface_name);
        let subtitle = if net.nickname.is_some() {
            format!(
                "{} • {} • {}{}",
                net.interface_name,
                net.kind_label,
                net.hardware_name.as_deref().unwrap_or(&net.operstate),
                if net.connected {
                    format!(" • {speed_part}")
                } else {
                    String::new()
                }
            )
        } else {
            format!(
                "{} • {}{}",
                net.kind_label,
                net.hardware_name.as_deref().unwrap_or(&net.operstate),
                if net.connected {
                    format!(" • {speed_part}")
                } else {
                    String::new()
                }
            )
        };

        let exp = adw::ExpanderRow::builder()
            .title(esc(title_text))
            .subtitle(esc(&subtitle))
            .build();
        let net_icon = Image::from_icon_name(if net.is_wireless {
            "network-wireless-symbolic"
        } else {
            "network-wired-symbolic"
        });
        net_icon.add_css_class("dim-label");
        exp.add_prefix(&net_icon);

        if net.connected {
            let badge_cls = if !net.is_wireless && net.speed_mbps.unwrap_or(1000) <= 100 {
                "badge-warning"
            } else {
                "badge-connected"
            };
            let badge_txt = if let Some(spd) = net.speed_mbps {
                if spd >= 1000 {
                    format!("{}G", spd / 1000)
                } else {
                    format!("{spd}M")
                }
            } else {
                "Connected".to_string()
            };
            exp.add_suffix(&pill_label(&badge_txt, badge_cls));
        } else {
            exp.add_suffix(&pill_label("Empty", "badge-empty"));
        }

        let net_label_row = kv_row(
            "Port Label",
            net.nickname.as_deref().unwrap_or(&net.interface_name),
        );
        net_label_row.add_suffix(&rename_port_button(
            format!("net:{}", net.interface_name),
            net.interface_name.clone(),
            net.nickname.clone(),
            Rc::clone(on_rename_port),
        ));
        exp.add_row(&net_label_row);
        exp.add_row(&kv_row("Status", &net.operstate));
        if let Some(spd) = net.speed_mbps {
            let speed_row = kv_row("Link Speed", &format!("{spd} Mbps"));
            if !net.is_wireless {
                speed_row.add_suffix(&info_button(
                    "Ethernet Link Speed",
                    "Shows the currently negotiated link speed between your NIC and router/switch. If a Gigabit or 2.5G port shows 100 Mbps, check for a damaged cable, older Cat5 cable, or a 100 Mbps switch port.",
                ));
            }
            exp.add_row(&speed_row);
        }
        if let Some(duplex) = &net.duplex {
            exp.add_row(&kv_row("Duplex", duplex));
        }
        if let Some(mac) = &net.mac_address {
            exp.add_row(&kv_row_mono("MAC Address", mac));
        }
        if let Some(mtu) = net.mtu {
            exp.add_row(&kv_row_mono("MTU", &mtu.to_string()));
        }
        if let Some(drv) = &net.driver {
            exp.add_row(&kv_row_mono("Kernel Driver", drv));
        }
        if let Some(pci) = &net.pci_address {
            exp.add_row(&kv_row_mono("PCI Address", pci));
        }
        exp.add_row(&kv_row_mono("Sysfs Path", &net.sysfs_path));

        grp.add(&exp);
    }

    grp
}

fn build_audio_group(jacks: &[AudioJack]) -> adw::PreferencesGroup {
    let plugged = jacks
        .iter()
        .filter(|j| j.plugged_in == Some(true) && !j.phantom)
        .count();
    let grp = adw::PreferencesGroup::builder()
        .title(esc(&format!(
            "Audio Jacks ({} physical • {plugged} plugged in)",
            jacks.len()
        )))
        .description("3.5mm analog jacks and optical S/PDIF ports from HD-Audio codecs")
        .build();

    for j in jacks {
        let subtitle = format!(
            "{} • {} • {} • {}",
            j.location, j.connector, j.direction, j.codec_name
        );
        let exp = adw::ExpanderRow::builder()
            .title(esc(&j.label))
            .subtitle(esc(&subtitle))
            .build();
        let jack_icon = Image::from_icon_name(if j.connector.contains("3.5mm") {
            "stereo-jack-symbolic"
        } else {
            "audio-card-symbolic"
        });
        jack_icon.add_css_class("dim-label");
        exp.add_prefix(&jack_icon);

        if j.phantom {
            exp.add_suffix(&pill_label("No Sense", "badge-info"));
        } else if j.plugged_in == Some(true) {
            exp.add_suffix(&pill_label("Plugged In", "badge-connected"));
        } else if j.plugged_in == Some(false) {
            exp.add_suffix(&pill_label("Empty", "badge-empty"));
        }

        exp.add_row(&kv_row("Connector", &j.connector));
        exp.add_row(&kv_row("Location", &j.location));
        exp.add_row(&kv_row("Color Coding", &j.color));
        exp.add_row(&kv_row("Direction", &j.direction));
        let sense_str = if j.phantom {
            "Not supported (optical / phantom jack)"
        } else if j.plugged_in == Some(true) {
            "Device detected"
        } else if j.plugged_in == Some(false) {
            "Nothing plugged in"
        } else {
            "Unknown"
        };
        let sense_row = kv_row("Jack Presence", sense_str);
        if j.phantom {
            sense_row.add_suffix(&info_button(
                "No Plug-In Sensing",
                "Optical S/PDIF ports and certain motherboard headers do not have a physical switch to detect whether a cable is plugged in, so Linux reports them as phantom jacks.",
            ));
        }
        exp.add_row(&sense_row);
        exp.add_row(&kv_row("Audio Codec", &format!("{} (card{})", j.codec_name, j.card_index)));
        exp.add_row(&kv_row_mono("Codec Node / Pin Default", &format!("{} • {}", j.node_id, j.pin_default_hex)));

        grp.add(&exp);
    }

    grp
}

fn build_nvme_group(slots: &[NvmeSlot]) -> adw::PreferencesGroup {
    let grp = adw::PreferencesGroup::builder()
        .title(esc(&format!("M.2 / NVMe Slots ({})", slots.len())))
        .description("Connected NVMe SSDs and negotiated PCIe generation / lane widths")
        .build();

    for n in slots {
        let cap = n
            .capacity_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "Unknown size".to_string());
        let cur_info = n.current_link_speed.as_deref().map(pcie_speed_to_gen);
        let max_info = n.max_link_speed.as_deref().map(pcie_speed_to_gen);
        let slot_info = n.slot_max_link_speed.as_deref().map(pcie_speed_to_gen);
        let path_info = n.path_max_link_speed.as_deref().map(pcie_speed_to_gen);

        let cur_badge = match (&cur_info, n.current_link_width) {
            (Some((Some(g), _)), Some(w)) => format!("Gen {g} ×{w}"),
            (Some((Some(g), _)), None) => format!("Gen {g}"),
            _ => "NVMe".to_string(),
        };

        let is_downgraded = match (
            cur_info.as_ref().and_then(|(g, _)| *g),
            max_info.as_ref().and_then(|(g, _)| *g),
            n.current_link_width,
            n.max_link_width,
        ) {
            (Some(cg), Some(mg), _, _) if cg < mg => true,
            (_, _, Some(cw), Some(mw)) if cw < mw => true,
            _ => false,
        };

        let topo_short = if n.is_cpu_direct {
            "CPU-Direct"
        } else {
            "Chipset"
        };
        let subtitle = format!(
            "{} • {cap} • {topo_short} • {}",
            n.name,
            n.device_node.as_deref().unwrap_or("no namespace")
        );
        let exp = adw::ExpanderRow::builder()
            .title(esc(&n.model))
            .subtitle(esc(&subtitle))
            .build();
        let nvme_icon = Image::from_icon_name("drive-harddisk-solidstate-symbolic");
        nvme_icon.add_css_class("dim-label");
        exp.add_prefix(&nvme_icon);
        exp.add_suffix(&pill_label(
            &cur_badge,
            if is_downgraded {
                "badge-info"
            } else {
                "speed-5g"
            },
        ));

        let topo_row = kv_row(
            "Slot Topology",
            if n.is_cpu_direct {
                "CPU-Direct"
            } else {
                "Via Chipset / PCIe Switch"
            },
        );
        topo_row.add_suffix(&info_button(
            "CPU-Direct vs. Chipset",
            "CPU-Direct M.2 slots wire straight to your processor for lowest latency and dedicated bandwidth. Chipset M.2 slots route through the motherboard's chipset switch and share the CPU↔chipset uplink with SATA, USB, and other devices.",
        ));
        exp.add_row(&topo_row);

        if let Some((_, cur_label)) = &cur_info {
            let w_str = n
                .current_link_width
                .map(|w| format!(" ×{w}"))
                .unwrap_or_default();
            let row = kv_row("Negotiated Link", &format!("{cur_label}{w_str}"));
            if is_downgraded {
                let path_note = match path_info.as_ref().and_then(|(g, _)| *g) {
                    Some(pg) if cur_info.as_ref().and_then(|(g, _)| *g) == Some(pg) => {
                        let addr = n
                            .path_bottleneck_pci
                            .as_deref()
                            .unwrap_or("upstream root port");
                        format!("The end-to-end PCIe path to the CPU is capped at Gen {pg} by {addr}, so this drive is already running at the maximum speed supported by your current CPU/motherboard path.")
                    }
                    _ => "This drive is running below its maximum supported PCIe generation or lane width.".to_string(),
                };
                row.add_suffix(&info_button("PCIe Link Speed", &path_note));
            }
            exp.add_row(&row);
        }
        if let Some((_, max_label)) = &max_info {
            let w_str = n
                .max_link_width
                .map(|w| format!(" ×{w}"))
                .unwrap_or_default();
            exp.add_row(&kv_row("Drive Max Capability", &format!("{max_label}{w_str}")));
        }
        if let Some((_, path_label)) = &path_info {
            let w_str = n
                .path_max_link_width
                .map(|w| format!(" ×{w}"))
                .unwrap_or_default();
            let via = n
                .path_bottleneck_pci
                .as_deref()
                .map(|a| format!(" (capped by {a})"))
                .unwrap_or_default();
            let path_row = kv_row("End-to-End Path Max", &format!("{path_label}{w_str}{via}"));
            path_row.add_suffix(&info_button(
                "End-to-End Path Max",
                "Even if a chipset M.2 slot reports PCIe 4.0 locally, the real ceiling is the slowest link anywhere along the chain back to the CPU (including the CPU↔chipset uplink).",
            ));
            exp.add_row(&path_row);
        }
        if !n.is_cpu_direct
            && let Some((_, slot_label)) = &slot_info
        {
            let w_str = n
                .slot_max_link_width
                .map(|w| format!(" ×{w}"))
                .unwrap_or_default();
            exp.add_row(&kv_row("Immediate Slot Max", &format!("{slot_label}{w_str}")));
        }
        if !n.pcie_chain.is_empty() {
            exp.add_row(&kv_row_mono("PCIe Route (to CPU)", &n.pcie_chain.join(" → ")));
        }
        if let Some(cap_bytes) = n.capacity_bytes {
            exp.add_row(&kv_row("Capacity", &format_bytes(cap_bytes)));
        }
        if let Some(vn) = &n.vendor_name {
            exp.add_row(&kv_row("Controller Vendor", vn));
        }
        if let Some(sn) = &n.serial {
            exp.add_row(&kv_row_mono("Serial Number", sn));
        }
        if let Some(fw) = &n.firmware_rev {
            exp.add_row(&kv_row_mono("Firmware", fw));
        }
        if let Some(pci) = &n.pci_address {
            exp.add_row(&kv_row_mono("PCI Address", pci));
        }
        if let Some(dev) = &n.device_node {
            exp.add_row(&kv_row_mono("Device Node", dev));
        }

        grp.add(&exp);
    }

    grp
}

fn build_sata_group(
    ports: &[SataPort],
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) -> adw::PreferencesGroup {
    let connected = ports.iter().filter(|p| p.connected).count();
    let empty = ports.len().saturating_sub(connected);
    let grp = adw::PreferencesGroup::builder()
        .title(esc(&format!(
            "SATA Ports ({connected} connected • {empty} empty)"
        )))
        .description("Internal AHCI / SATA storage ports and negotiated link speeds")
        .build();

    for p in ports {
        let default_label = format!("SATA Port {} ({})", p.port_no, p.id);
        if p.connected {
            let model = p.model.as_deref().unwrap_or("Connected SATA Drive");
            let cap = p
                .capacity_bytes
                .map(|b| format!(" • {}", format_bytes(b)))
                .unwrap_or_default();
            let spd = p.link_speed.as_deref().unwrap_or("Connected");
            let title_text = p.nickname.as_deref().unwrap_or(model);
            let subtitle = if p.nickname.is_some() {
                format!(
                    "{model} • {} • {}{cap}",
                    p.id,
                    p.device_node.as_deref().unwrap_or("device")
                )
            } else {
                format!(
                    "{} • {}{cap}",
                    p.id,
                    p.device_node.as_deref().unwrap_or("device")
                )
            };
            let exp = adw::ExpanderRow::builder()
                .title(esc(title_text))
                .subtitle(esc(&subtitle))
                .build();
            let sata_icon = Image::from_icon_name("drive-harddisk-symbolic");
            sata_icon.add_css_class("dim-label");
            exp.add_prefix(&sata_icon);
            exp.add_suffix(&pill_label(spd, "speed-5g"));

            let label_row = kv_row("Port Label", p.nickname.as_deref().unwrap_or(&default_label));
            label_row.add_suffix(&rename_port_button(
                format!("sata:{}", p.id),
                default_label,
                p.nickname.clone(),
                Rc::clone(on_rename_port),
            ));
            exp.add_row(&label_row);
            exp.add_row(&kv_row("Port ID", &p.id));
            exp.add_row(&kv_row("Link Speed", spd));
            if let Some(cap_bytes) = p.capacity_bytes {
                exp.add_row(&kv_row("Capacity", &format_bytes(cap_bytes)));
            }
            if let Some(dev) = &p.device_node {
                exp.add_row(&kv_row_mono("Device Node", dev));
            }
            if let Some(fw) = &p.firmware_rev {
                exp.add_row(&kv_row_mono("Firmware", fw));
            }
            if let Some(qd) = p.queue_depth {
                exp.add_row(&kv_row_mono("Queue Depth (NCQ)", &qd.to_string()));
            }
            grp.add(&exp);
        } else {
            let title_text = p.nickname.as_deref().unwrap_or(&default_label);
            let sub_text = if p.nickname.is_some() {
                format!("{} • No drive attached", p.id)
            } else {
                "No drive attached".to_string()
            };
            let row = adw::ActionRow::builder()
                .title(esc(title_text))
                .subtitle(esc(&sub_text))
                .build();
            let sata_icon = Image::from_icon_name("drive-harddisk-symbolic");
            sata_icon.add_css_class("dim-label");
            row.add_prefix(&sata_icon);
            row.add_suffix(&rename_port_button(
                format!("sata:{}", p.id),
                default_label,
                p.nickname.clone(),
                Rc::clone(on_rename_port),
            ));
            row.add_suffix(&pill_label("Empty", "badge-empty"));
            grp.add(&row);
        }
    }

    grp
}
