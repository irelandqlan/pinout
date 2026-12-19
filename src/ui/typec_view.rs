use crate::backend::model::SystemSnapshot;
use crate::ui::helpers::{clear_box, esc, info_button, kv_row, kv_row_mono, pill_label};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Orientation, PolicyType, ScrolledWindow};
use libadwaita as adw;
use libadwaita::prelude::*;

pub struct TypeCView {
    pub widget: ScrolledWindow,
    content: GtkBox,
}

impl TypeCView {
    pub fn new() -> Self {
        let content = GtkBox::new(Orientation::Vertical, 18);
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

        Self { widget, content }
    }

    pub fn update(&self, snapshot: &SystemSnapshot) {
        clear_box(&self.content);

        if snapshot.typec_ports.is_empty() && snapshot.thunderbolt_devices.is_empty() {
            let status = adw::StatusPage::builder()
                .icon_name("network-wired-disconnected-symbolic")
                .title("No USB-C PD or Thunderbolt Interfaces Found")
                .description(
                    "This system does not currently expose /sys/class/typec or /sys/bus/thunderbolt.\n\n\
                     On laptops, USB4/Thunderbolt docks, and motherboards with UCSI or TCPM drivers, \
                     Pinout displays live Power Delivery wattage, PDOs, cable E-Marker ratings, \
                     Alt Modes, and Thunderbolt lane speeds here.",
                )
                .build();
            self.content.append(&status);
            return;
        }

        if snapshot.typec_ports.is_empty() && !snapshot.thunderbolt_devices.is_empty() {
            let note_grp = adw::PreferencesGroup::new();
            let note_row = adw::ActionRow::builder()
                .title("No /sys/class/typec (USB-C PD) Interface Exposed")
                .subtitle(
                    "Your system exposes Thunderbolt/USB4 hardware below, but firmware does not \
                     expose UCSI USB-C Power Delivery or E-Marker telemetry. USB-C data devices \
                     still appear under the USB tab when plugged in.",
                )
                .build();
            note_grp.add(&note_row);
            self.content.append(&note_grp);
        }

        // USB-C Ports
        for port in &snapshot.typec_ports {
            let grp = adw::PreferencesGroup::builder()
                .title(&esc(&format!("USB-C Port: {}", port.name)))
                .description(&esc(&port.sysfs_path))
                .build();

            let status_row = adw::ActionRow::builder()
                .title("Connection Status")
                .subtitle(if port.partner.is_some() {
                    "Partner connected"
                } else {
                    "Empty / No partner detected"
                })
                .build();
            if port.partner.is_some() {
                status_row.add_suffix(&pill_label("CONNECTED", "badge-connected"));
            } else {
                status_row.add_suffix(&pill_label("EMPTY", "badge-empty"));
            }
            grp.add(&status_row);

            if let Some(r) = &port.power_role {
                grp.add(&kv_row("Power Role", r));
            }
            if let Some(r) = &port.data_role {
                grp.add(&kv_row("Data Role", r));
            }
            if let Some(m) = &port.power_operation_mode {
                let row = kv_row("Power Operation Mode", m);
                row.add_suffix(&info_button(
                    "Power Operation Mode",
                    "Shows the negotiated USB-C current/power mode: 'default' (2.5W/4.5W), '1.5A' (7.5W), '3.0A' (15W), or 'usb_power_delivery' (up to 100W / 240W EPR via USB PD).",
                ));
                grp.add(&row);
            }
            if let Some(o) = &port.orientation {
                grp.add(&kv_row("Plug Orientation", o));
            }
            if let Some(v) = &port.vconn_source {
                grp.add(&kv_row("VCONN Source", v));
            }
            if let Some(rev) = &port.usb_typec_revision {
                grp.add(&kv_row("USB Type-C Revision", rev));
            }
            if let Some(rev) = &port.usb_power_delivery_revision {
                grp.add(&kv_row("USB PD Revision", rev));
            }

            // Live Power Supply Telemetry
            if let Some(ps) = &port.power_supply {
                let ps_exp = adw::ExpanderRow::builder()
                    .title(&esc(&format!("Live Power Telemetry ({})", ps.name)))
                    .subtitle(&esc(&format!(
                        "{} • {}",
                        ps.power_now_w
                            .map(|w| format!("{w:.2} W"))
                            .unwrap_or_else(|| "- W".to_string()),
                        ps.usb_type.as_deref().unwrap_or("USB")
                    )))
                    .expanded(true)
                    .build();
                if let Some(v) = ps.voltage_now_mv {
                    ps_exp.add_row(&kv_row(
                        "Live Voltage",
                        &format!("{:.2} V ({v:.0} mV)", v / 1000.0),
                    ));
                }
                if let Some(c) = ps.current_now_ma {
                    ps_exp.add_row(&kv_row(
                        "Live Current",
                        &format!("{:.2} A ({c:.0} mA)", c / 1000.0),
                    ));
                }
                if let Some(w) = ps.power_now_w {
                    ps_exp.add_row(&kv_row("Live Power", &format!("{w:.2} W")));
                }
                if let Some(vmax) = ps.voltage_max_mv {
                    ps_exp.add_row(&kv_row("Max Voltage", &format!("{:.2} V", vmax / 1000.0)));
                }
                if let Some(cmax) = ps.current_max_ma {
                    ps_exp.add_row(&kv_row("Max Current", &format!("{:.2} A", cmax / 1000.0)));
                }
                grp.add(&ps_exp);
            }

            // Cable E-Marker
            if let Some(cable) = &port.cable {
                let cable_exp = adw::ExpanderRow::builder()
                    .title("Cable E-Marker")
                    .subtitle(&esc(&format!(
                        "{} • {}",
                        cable.decoded_speed.as_deref().unwrap_or("Unknown speed"),
                        cable.decoded_current.as_deref().unwrap_or("Unknown current")
                    )))
                    .expanded(true)
                    .build();
                if let Some(t) = &cable.cable_type {
                    cable_exp.add_row(&kv_row("Cable Type", t));
                }
                if let Some(pt) = &cable.plug_type {
                    cable_exp.add_row(&kv_row("Plug Type", pt));
                }
                if let Some(s) = &cable.decoded_speed {
                    cable_exp.add_row(&kv_row("Rated Data Speed", s));
                }
                if let Some(c) = &cable.decoded_current {
                    cable_exp.add_row(&kv_row("Rated Current", c));
                }
                if let Some(epr) = cable.decoded_epr {
                    cable_exp.add_row(&kv_row(
                        "EPR 240W Capable",
                        if epr { "Yes" } else { "No" },
                    ));
                }
                if let Some(vdo) = &cable.product_type_vdo1 {
                    cable_exp.add_row(&kv_row_mono("Product Type VDO1", vdo));
                }
                grp.add(&cable_exp);
            }

            // Partner PDOs & Alt Modes
            if let Some(partner) = &port.partner {
                let p_exp = adw::ExpanderRow::builder()
                    .title("Connected Partner")
                    .subtitle(&esc(&format!(
                        "USB PD: {} • {} Source PDO(s) • {} Alt Mode(s)",
                        if partner.supports_usb_power_delivery {
                            "Yes"
                        } else {
                            "No"
                        },
                        partner.pd_source_pdos.len(),
                        partner.alt_modes.len()
                    )))
                    .expanded(true)
                    .build();

                for pdo in &partner.pd_source_pdos {
                    p_exp.add_row(&kv_row(&format!("Source PDO #{}", pdo.index), &pdo.summary));
                }
                for pdo in &partner.pd_sink_pdos {
                    p_exp.add_row(&kv_row(&format!("Sink PDO #{}", pdo.index), &pdo.summary));
                }
                for am in &partner.alt_modes {
                    let active = match am.active {
                        Some(true) => "Active",
                        Some(false) => "Inactive",
                        None => "-",
                    };
                    p_exp.add_row(&kv_row(
                        &format!("Alt Mode: {} (0x{})", am.svid_name, am.svid),
                        &format!("State: {active} • VDO: {}", am.vdo.as_deref().unwrap_or("-")),
                    ));
                }
                grp.add(&p_exp);
            }

            self.content.append(&grp);
        }

        // Thunderbolt / USB4
        if !snapshot.thunderbolt_devices.is_empty() {
            let tb_grp = adw::PreferencesGroup::builder()
                .title("Thunderbolt / USB4")
                .description("Detected domains and routers from /sys/bus/thunderbolt")
                .build();

            for tb in &snapshot.thunderbolt_devices {
                let title = match (&tb.vendor_name, &tb.device_name) {
                    (Some(v), Some(d)) => format!("{v} {d}"),
                    (None, Some(d)) => d.clone(),
                    _ => tb.sys_name.clone(),
                };
                let gen_label = tb
                    .generation
                    .map(|g| {
                        if g >= 4 {
                            "USB4".to_string()
                        } else {
                            format!("Thunderbolt {g}")
                        }
                    })
                    .unwrap_or_else(|| {
                        if tb.is_domain {
                            "Domain".to_string()
                        } else {
                            "Router".to_string()
                        }
                    });

                let exp = adw::ExpanderRow::builder()
                    .title(&esc(&title))
                    .subtitle(&esc(&format!("{} • {}", tb.sys_name, gen_label)))
                    .build();
                exp.add_suffix(&pill_label(&gen_label, "speed-usb4"));

                if let (Some(rx), Some(lanes)) = (&tb.rx_speed, tb.rx_lanes) {
                    exp.add_row(&kv_row("RX Link", &format!("{rx} × {lanes} lane(s)")));
                }
                if let (Some(tx), Some(lanes)) = (&tb.tx_speed, tb.tx_lanes) {
                    exp.add_row(&kv_row("TX Link", &format!("{tx} × {lanes} lane(s)")));
                }
                if let Some(auth) = &tb.authorized {
                    exp.add_row(&kv_row("Authorized", auth));
                }
                if let Some(sec) = &tb.security_level {
                    exp.add_row(&kv_row("Security / State", sec));
                }
                if let Some(drv) = tb.raw_sysfs.get("driver") {
                    exp.add_row(&kv_row_mono("Kernel Driver", drv));
                }
                if let Some(nvm) = &tb.nvm_version {
                    exp.add_row(&kv_row_mono("NVM Firmware", nvm));
                }
                if let Some(uid) = &tb.unique_id {
                    exp.add_row(&kv_row_mono("UUID", uid));
                }
                exp.add_row(&kv_row_mono("Sysfs Path", &tb.sysfs_path));
                tb_grp.add(&exp);
            }
            self.content.append(&tb_grp);
        }
    }
}
