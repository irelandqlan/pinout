use crate::backend::model::{PhysicalUsbPort, SystemSnapshot, UsbDevice, plural};
use crate::ui::helpers::{clear_box, esc, pill_label, severity_badge, speed_badge, stat_card};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, FlowBox, FlowBoxChild, Image, Orientation, PolicyType, ScrolledWindow,
    SelectionMode,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

pub struct OverviewView {
    pub widget: ScrolledWindow,
    content: GtkBox,
    on_select_usb: Rc<dyn Fn(String)>,
    on_select_typec: Rc<dyn Fn()>,
    on_select_display: Rc<dyn Fn(String)>,
    on_open_ports: Rc<dyn Fn()>,
}

impl OverviewView {
    pub fn new(
        on_select_usb: impl Fn(String) + 'static,
        on_select_typec: impl Fn() + 'static,
        on_select_display: impl Fn(String) + 'static,
        on_open_ports: impl Fn() + 'static,
    ) -> Self {
        let content = GtkBox::new(Orientation::Vertical, 20);
        content.set_margin_top(20);
        content.set_margin_bottom(24);
        content.set_margin_start(20);
        content.set_margin_end(20);

        let clamp = adw::Clamp::builder()
            .maximum_size(1040)
            .tightening_threshold(640)
            .child(&content)
            .build();

        let widget = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .child(&clamp)
            .build();

        Self {
            widget,
            content,
            on_select_usb: Rc::new(on_select_usb),
            on_select_typec: Rc::new(on_select_typec),
            on_select_display: Rc::new(on_select_display),
            on_open_ports: Rc::new(on_open_ports),
        }
    }

    pub fn update(&self, snapshot: &SystemSnapshot) {
        clear_box(&self.content);
        let summary = snapshot.summary();

        // 1. Top Summary Stat Cards (responsive FlowBox: 4 across -> 2x2 -> 1 col, non-clickable)
        let cards_flow = FlowBox::builder()
            .homogeneous(true)
            .selection_mode(SelectionMode::None)
            .activate_on_single_click(false)
            .min_children_per_line(1)
            .max_children_per_line(4)
            .column_spacing(12)
            .row_spacing(12)
            .build();

        let add_stat_card = |flow: &FlowBox, card: GtkBox| {
            let child = FlowBoxChild::builder()
                .child(&card)
                .focusable(false)
                .can_target(false)
                .build();
            flow.insert(&child, -1);
        };

        add_stat_card(
            &cards_flow,
            stat_card(
                "USB DEVICES",
                &summary.usb_devices_connected.to_string(),
                &format!(
                    "{} occupied • {} open • {} mA",
                    summary.usb_ports_occupied, summary.usb_ports_empty, summary.total_usb_power_ma
                ),
            ),
        );

        add_stat_card(
            &cards_flow,
            stat_card(
                "DISPLAY OUTPUTS",
                &format!("{} / {}", summary.display_connected, summary.display_total),
                &format!(
                    "{} connected • {} open",
                    summary.display_connected, summary.display_empty
                ),
            ),
        );

        let (third_title, third_value, third_sub) = if summary.typec_ports > 0 {
            let mut sub = format!(
                "{} active • {} open (kernel-reported)",
                summary.typec_connected,
                summary.typec_ports.saturating_sub(summary.typec_connected)
            );
            if summary.thunderbolt_devices > 0 {
                sub.push_str(&format!(" • {} TB/USB4", summary.thunderbolt_devices));
            }
            (
                if summary.thunderbolt_devices > 0 {
                    "TYPE-C PD & TB"
                } else {
                    "TYPE-C PD PORTS"
                },
                format!("{} / {}", summary.typec_connected, summary.typec_ports),
                sub,
            )
        } else if summary.thunderbolt_devices > 0 {
            let n = summary.thunderbolt_devices;
            let noun = plural(n, "controller or device", "controllers or devices");
            (
                "THUNDERBOLT / USB4",
                n.to_string(),
                format!("{n} {noun} detected"),
            )
        } else if summary.network_total > 0 {
            (
                "NETWORK & STORAGE",
                format!("{} / {}", summary.network_connected, summary.network_total),
                format!(
                    "{} SATA • {} NVMe",
                    summary.sata_connected, summary.nvme_count
                ),
            )
        } else {
            let drives = summary.sata_connected + summary.nvme_count;
            (
                "STORAGE DRIVES",
                drives.to_string(),
                format!(
                    "{} SATA • {} NVMe",
                    summary.sata_connected, summary.nvme_count
                ),
            )
        };
        add_stat_card(&cards_flow, stat_card(third_title, &third_value, &third_sub));

        let diag_total = summary.critical_count + summary.warning_count + summary.info_count;
        let diag_value = match diag_total {
            0 => "Healthy".to_string(),
            1 => "1 Note".to_string(),
            n => format!("{n} Notes"),
        };
        add_stat_card(
            &cards_flow,
            stat_card(
                "DIAGNOSTICS",
                &diag_value,
                &format!(
                    "{} critical • {} warning • {} info",
                    summary.critical_count, summary.warning_count, summary.info_count
                ),
            ),
        );

        self.content.append(&cards_flow);

        // 2. Diagnostics (only expanded list if there are findings, otherwise compact healthy row)
        if !snapshot.diagnostics.is_empty() {
            let diag_group = adw::PreferencesGroup::builder()
                .title(esc("Diagnostics & Bottleneck Checks"))
                .description(esc("Detected speed bottlenecks, cable limits, power issues, or driver warnings"))
                .build();

            for d in &snapshot.diagnostics {
                let row = adw::ExpanderRow::builder()
                    .title(esc(&d.title))
                    .subtitle(esc(&format!("{} • Target: {}", d.category, d.target_id)))
                    .build();
                row.add_suffix(&severity_badge(d.severity));

                let detail_row = adw::ActionRow::builder()
                    .title("Details")
                    .subtitle(esc(&d.detail))
                    .build();
                let rec_row = adw::ActionRow::builder()
                    .title("Recommendation")
                    .subtitle(esc(&d.recommendation))
                    .build();
                row.add_row(&detail_row);
                row.add_row(&rec_row);
                diag_group.add(&row);
            }
            self.content.append(&diag_group);
        }

        // 3. Connected USB Devices (what's actually plugged in!)
        let mut connected_usb: Vec<(&PhysicalUsbPort, &UsbDevice)> = Vec::new();
        for ctrl in &snapshot.usb_controllers {
            for phys in &ctrl.physical_ports {
                if let Some(dev) = &phys.device {
                    collect_connected_usb(phys, dev, &mut connected_usb);
                }
            }
        }

        let usb_group = adw::PreferencesGroup::builder()
            .title(esc(&format!(
                "Connected USB Devices ({})",
                connected_usb.len()
            )))
            .description(esc(&format!(
                "Total requested USB bus power: {} mA ({:.2} W @ 5V)",
                summary.total_usb_power_ma,
                (summary.total_usb_power_ma as f64 * 5.0) / 1000.0
            )))
            .build();

        if connected_usb.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No USB devices connected")
                .build();
            usb_group.add(&row);
        } else {
            for (phys, dev) in connected_usb {
                let power = dev
                    .max_power_ma
                    .map(|m| format!("{m} mA"))
                    .unwrap_or_else(|| "0 mA".to_string());
                let subtitle = format!(
                    "{} • {} • {} • {}",
                    dev.display_vendor(),
                    phys.display_label,
                    dev.speed_label,
                    power
                );
                let row = adw::ActionRow::builder()
                    .title(esc(&dev.display_name()))
                    .subtitle(esc(&subtitle))
                    .activatable(true)
                    .build();
                row.add_suffix(&speed_badge(dev.speed_tier));
                let chevron = Image::from_icon_name("go-next-symbolic");
                chevron.add_css_class("dim-label");
                row.add_suffix(&chevron);
                let sys_name = dev.sys_name.clone();
                let cb = Rc::clone(&self.on_select_usb);
                row.connect_activated(move |_| cb(sys_name.clone()));
                usb_group.add(&row);
            }
        }
        self.content.append(&usb_group);

        // 4. Connected Displays
        let connected_displays: Vec<_> = snapshot
            .display_ports
            .iter()
            .filter(|d| d.connected)
            .collect();

        let disp_group = adw::PreferencesGroup::builder()
            .title(esc(&format!(
                "Connected Displays ({})",
                connected_displays.len()
            )))
            .build();

        if connected_displays.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No displays connected")
                .build();
            disp_group.add(&row);
        } else {
            for d in connected_displays {
                let monitor = d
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
                    .map(|m| format!("{}×{} @ {:.0} Hz", m.width, m.height, m.refresh_hz))
                    .or_else(|| d.modes.first().cloned())
                    .unwrap_or_else(|| "Active".to_string());
                let size = d
                    .edid
                    .as_ref()
                    .and_then(|e| e.diagonal_inches)
                    .map(|in_| format!(" • {in_:.1}\""))
                    .unwrap_or_default();

                let label = d.nickname.as_deref().unwrap_or(&d.connector_name);
                let row = adw::ActionRow::builder()
                    .title(esc(&format!("{label} — {monitor}")))
                    .subtitle(esc(&format!("{} • {mode}{size}", d.connector_type)))
                    .activatable(true)
                    .build();
                row.add_suffix(&pill_label("Connected", "badge-connected"));
                let chevron = Image::from_icon_name("go-next-symbolic");
                chevron.add_css_class("dim-label");
                row.add_suffix(&chevron);
                let disp_id = d.id.clone();
                let cb = Rc::clone(&self.on_select_display);
                row.connect_activated(move |_| cb(disp_id.clone()));
                disp_group.add(&row);
            }
        }
        self.content.append(&disp_group);

        // 5. Compact Available Ports Summary (instead of repeating dozens of empty rows!)
        let open_group = adw::PreferencesGroup::builder()
            .title("Available Open Ports")
            .description("Summary of unused physical sockets (view full details in the USB and Displays tabs)")
            .build();

        let mut open_usb3 = 0usize;
        let mut open_usb2 = 0usize;
        for ctrl in &snapshot.usb_controllers {
            for p in &ctrl.physical_ports {
                if p.device.is_none() && p.connect_type != "not used" {
                    if p.max_speed_mbps.unwrap_or(0) >= 5000 {
                        open_usb3 += 1;
                    } else {
                        open_usb2 += 1;
                    }
                }
            }
        }
        let open_usb_total = open_usb3 + open_usb2;
        let usb_open_sub = if open_usb_total == 0 {
            "All physical USB ports are currently occupied".to_string()
        } else {
            format!("{open_usb3} SuperSpeed (USB 3.x) • {open_usb2} High Speed (USB 2.0)")
        };
        let usb_open_row = adw::ActionRow::builder()
            .title(esc(&format!("USB Sockets: {open_usb_total} open")))
            .subtitle(esc(&usb_open_sub))
            .build();
        open_group.add(&usb_open_row);

        let empty_disp_names: Vec<String> = snapshot
            .display_ports
            .iter()
            .filter(|d| !d.connected)
            .map(|d| d.connector_name.clone())
            .collect();
        let disp_open_sub = if empty_disp_names.is_empty() {
            "All detected display outputs are in use".to_string()
        } else {
            empty_disp_names.join(", ")
        };
        let disp_open_row = adw::ActionRow::builder()
            .title(esc(&format!(
                "Display Outputs: {} open",
                empty_disp_names.len()
            )))
            .subtitle(esc(&disp_open_sub))
            .build();
        open_group.add(&disp_open_row);

        if !snapshot.typec_ports.is_empty() || !snapshot.thunderbolt_devices.is_empty() {
            let mut parts = Vec::new();
            if summary.typec_ports > 0 {
                parts.push(format!(
                    "{} / {} reported Type-C PD active",
                    summary.typec_connected, summary.typec_ports
                ));
            }
            if summary.thunderbolt_devices > 0 {
                let n = summary.thunderbolt_devices;
                let noun = plural(
                    n,
                    "Thunderbolt / USB4 controller or device",
                    "Thunderbolt / USB4 controllers or devices",
                );
                parts.push(format!("{n} {noun}"));
            }
            let tc_row = adw::ActionRow::builder()
                .title(esc("USB-C PD & Thunderbolt"))
                .subtitle(esc(&parts.join(" • ")))
                .activatable(true)
                .build();
            let tc_chevron = Image::from_icon_name("go-next-symbolic");
            tc_chevron.add_css_class("dim-label");
            tc_row.add_suffix(&tc_chevron);
            let tc_cb = Rc::clone(&self.on_select_typec);
            tc_row.connect_activated(move |_| tc_cb());
            open_group.add(&tc_row);
        }

        // Quick jump rows for Network, Audio Jacks, and Storage Ports
        let other_sub = format!(
            "{} / {} network connected • {} / {} audio jacks plugged • {} / {} SATA • {} NVMe",
            summary.network_connected,
            summary.network_total,
            summary.audio_jacks_plugged,
            summary.audio_jacks_total,
            summary.sata_connected,
            summary.sata_total,
            summary.nvme_count
        );
        let other_row = adw::ActionRow::builder()
            .title(esc("Network, Audio & Storage Ports"))
            .subtitle(esc(&other_sub))
            .activatable(true)
            .build();
        let chevron = Image::from_icon_name("go-next-symbolic");
        chevron.add_css_class("dim-label");
        other_row.add_suffix(&chevron);
        let open_ports_cb = Rc::clone(&self.on_open_ports);
        other_row.connect_activated(move |_| open_ports_cb());
        open_group.add(&other_row);

        self.content.append(&open_group);
    }
}

fn collect_connected_usb<'a>(
    phys: &'a PhysicalUsbPort,
    dev: &'a UsbDevice,
    out: &mut Vec<(&'a PhysicalUsbPort, &'a UsbDevice)>,
) {
    out.push((phys, dev));
    for port in &dev.ports {
        if let Some(child) = &port.device {
            collect_connected_usb(phys, child, out);
        }
    }
}
