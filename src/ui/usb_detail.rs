use crate::backend::model::{
    Diagnostic, PhysicalUsbPort, SpeedTier, SystemSnapshot, ThunderboltDevice, TypeCPort,
    UsbController, UsbDevice, UsbPort, plural,
};
use crate::ui::helpers::{
    badge_wrap_box, clear_box, esc, format_duration_ms, info_button, kv_row, kv_row_mono,
    pill_label, rename_port_button, severity_badge, speed_badge,
};
use crate::ui::usb_view::UsbItemKey;
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Label, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

const INFO_CTRL_MAX_SPEED: &str = "Linux reports the maximum speed of the underlying USB host controller, not individual motherboard PCB trace or retimer limits. On many motherboards, some ports wired to a 10 Gbps controller are electrically capped at 5 Gbps (USB 3.2 Gen 1). Plug in a 10 Gbps device to verify a port's real speed.";
const INFO_VERIFIED_SPEED: &str = "Pinout automatically remembers the highest negotiated link speed ever observed on each physical port (saved in ~/.local/share/pinout/ports.json) so you can tell verified 10 Gbps ports apart from 5 Gbps-capped ports.";
const INFO_USB_SPEC_POWER: &str = "Standard PC USB ports provide up to 2.5 W (USB 2.0) or 4.5 W (USB 3.x) per the USB specification, which is why phones charge slowly from a desktop. Some motherboard USB-C or BC 1.2 ports supply 7.5 W–15 W via hardware resistor signaling, but Linux cannot detect that unless a USB-C Power Delivery controller is exposed under /sys/class/typec.";
const INFO_PAIRED_PORTS: &str = "A physical USB 3.x socket carries separate USB 2.0 and USB 3.x wires, so Linux exposes two logical root-hub ports linked as peers. Pinout merges them into a single physical port.";

pub fn usb_item_title(snap: &SystemSnapshot, item: &UsbItemKey) -> String {
    match item {
        UsbItemKey::TypeC(idx) => snap
            .typec_ports
            .get(*idx)
            .map(|p| format!("USB-C {}", p.name))
            .unwrap_or_else(|| "USB-C".to_string()),
        UsbItemKey::Thunderbolt(idx) => snap
            .thunderbolt_devices
            .get(*idx)
            .map(|tb| tb.device_name.clone().unwrap_or_else(|| tb.sys_name.clone()))
            .unwrap_or_else(|| "Thunderbolt".to_string()),
        UsbItemKey::Controller(idx) => snap
            .usb_controllers
            .get(*idx)
            .map(|c| c.controller_type.clone())
            .unwrap_or_else(|| "Controller".to_string()),
        UsbItemKey::Device { device, .. } => device.display_name(),
        UsbItemKey::EmptyPhysicalPort { ctrl_idx, phys_idx } => snap
            .usb_controllers
            .get(*ctrl_idx)
            .and_then(|c| c.physical_ports.get(*phys_idx))
            .map(|p| p.display_label.clone())
            .unwrap_or_else(|| "Empty Port".to_string()),
        UsbItemKey::EmptyHubPort { hub, port_idx } => hub
            .ports
            .get(*port_idx)
            .map(|p| format!("Hub Port {}", p.port_number))
            .unwrap_or_else(|| "Hub Port".to_string()),
    }
}

pub fn render_usb_detail(
    detail_box: &GtkBox,
    snap: &SystemSnapshot,
    item: &UsbItemKey,
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) {
    clear_box(detail_box);
    let diags = &snap.diagnostics;
    match item {
        UsbItemKey::TypeC(idx) => {
            if let Some(port) = snap.typec_ports.get(*idx) {
                render_typec_detail(detail_box, port);
            }
        }
        UsbItemKey::Thunderbolt(idx) => {
            if let Some(tb) = snap.thunderbolt_devices.get(*idx) {
                render_thunderbolt_detail(detail_box, tb);
            }
        }
        UsbItemKey::Controller(idx) => {
            if let Some(ctrl) = snap.usb_controllers.get(*idx) {
                render_controller_detail(detail_box, ctrl);
            }
        }
        UsbItemKey::Device {
            ctrl_idx,
            phys_idx,
            device,
        } => {
            let phys = phys_idx
                .and_then(|pi| snap.usb_controllers.get(*ctrl_idx)?.physical_ports.get(pi));
            render_device_detail(detail_box, device, phys, diags, on_rename_port);
        }
        UsbItemKey::EmptyPhysicalPort { ctrl_idx, phys_idx } => {
            if let Some(port) = snap
                .usb_controllers
                .get(*ctrl_idx)
                .and_then(|c| c.physical_ports.get(*phys_idx))
            {
                render_empty_phys_port_detail(detail_box, port, diags, on_rename_port);
            }
        }
        UsbItemKey::EmptyHubPort { hub, port_idx } => {
            if let Some(port) = hub.ports.get(*port_idx) {
                render_empty_hub_port_detail(detail_box, port, diags);
            }
        }
    }
}

fn add_port_speed_and_power_rows(grp: &adw::PreferencesGroup, port: &PhysicalUsbPort, unverified_text: &str) {
    let ctrl_max_row = kv_row("Controller Max Speed", &port.max_speed_label);
    ctrl_max_row.add_suffix(&info_button("Controller Max Speed", INFO_CTRL_MAX_SPEED));
    grp.add(&ctrl_max_row);

    let verified_str = match port.verified_max_speed_mbps {
        Some(v) => SpeedTier::from_mbps(Some(v), None).1,
        None => unverified_text.to_string(),
    };
    let verified_row = kv_row("Verified Port Speed", &verified_str);
    verified_row.add_suffix(&info_button("Verified Port Speed", INFO_VERIFIED_SPEED));
    grp.add(&verified_row);

    let spec_power = if port.max_speed_mbps.unwrap_or(0) >= 5000 {
        "4.5 W (5V @ 900 mA, USB 3.x spec)"
    } else {
        "2.5 W (5V @ 500 mA, USB 2.0 spec)"
    };
    let spec_pwr_row = kv_row("USB Spec Power Output", spec_power);
    spec_pwr_row.add_suffix(&info_button("USB Spec Power Output", INFO_USB_SPEC_POWER));
    grp.add(&spec_pwr_row);
}

fn render_typec_detail(detail_box: &GtkBox, port: &TypeCPort) {
    let hero = GtkBox::new(Orientation::Vertical, 8);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let title = Label::new(Some(&format!("USB-C Port: {}", port.name)));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("title-2");

    let mut badge_items = vec![if port.partner.is_some() {
        pill_label("CONNECTED", "badge-connected")
    } else {
        pill_label("EMPTY", "badge-empty")
    }];
    if let Some(w) = port.power_supply.as_ref().and_then(|ps| ps.power_now_w) {
        badge_items.push(pill_label(&format!("{w:.1} W Live"), "badge-info"));
    }
    if let Some(spd) = port.cable.as_ref().and_then(|c| c.decoded_speed.as_deref()) {
        if spd.contains("40") {
            badge_items.push(pill_label("40G Cable", "speed-usb4"));
        } else if spd.contains("20") || spd.contains("10") {
            badge_items.push(pill_label("10G/20G Cable", "speed-10g"));
        } else if spd.contains("5") {
            badge_items.push(pill_label("5G Cable", "speed-5g"));
        }
    }
    hero.append(&title);
    hero.append(&badge_wrap_box(badge_items));
    detail_box.append(&hero);

    let grp = adw::PreferencesGroup::builder()
        .title("USB-C Port Status")
        .build();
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
    grp.add(&kv_row_mono("Sysfs Path", &port.sysfs_path));
    detail_box.append(&grp);

    if let Some(ps) = &port.power_supply {
        let ps_grp = adw::PreferencesGroup::builder()
            .title(esc(&format!("Live Power Telemetry ({})", ps.name)))
            .build();
        if let Some(v) = ps.voltage_now_mv {
            ps_grp.add(&kv_row(
                "Live Voltage",
                &format!("{:.2} V ({v:.0} mV)", v / 1000.0),
            ));
        }
        if let Some(c) = ps.current_now_ma {
            ps_grp.add(&kv_row(
                "Live Current",
                &format!("{:.2} A ({c:.0} mA)", c / 1000.0),
            ));
        }
        if let Some(w) = ps.power_now_w {
            ps_grp.add(&kv_row("Live Power", &format!("{w:.2} W")));
        }
        if let Some(vmax) = ps.voltage_max_mv {
            ps_grp.add(&kv_row("Max Voltage", &format!("{:.2} V", vmax / 1000.0)));
        }
        if let Some(cmax) = ps.current_max_ma {
            ps_grp.add(&kv_row("Max Current", &format!("{:.2} A", cmax / 1000.0)));
        }
        detail_box.append(&ps_grp);
    }

    if let Some(cable) = &port.cable {
        let c_grp = adw::PreferencesGroup::builder()
            .title("Cable E-Marker")
            .build();
        if let Some(t) = &cable.cable_type {
            c_grp.add(&kv_row("Cable Type", t));
        }
        if let Some(pt) = &cable.plug_type {
            c_grp.add(&kv_row("Plug Type", pt));
        }
        if let Some(s) = &cable.decoded_speed {
            c_grp.add(&kv_row("Rated Data Speed", s));
        }
        if let Some(c) = &cable.decoded_current {
            c_grp.add(&kv_row("Rated Current", c));
        }
        if let Some(epr) = cable.decoded_epr {
            c_grp.add(&kv_row("EPR 240W Capable", if epr { "Yes" } else { "No" }));
        }
        if let Some(vdo) = &cable.product_type_vdo1 {
            c_grp.add(&kv_row_mono("Product Type VDO1", vdo));
        }
        detail_box.append(&c_grp);
    }

    if let Some(partner) = &port.partner {
        let p_grp = adw::PreferencesGroup::builder()
            .title("Connected Partner")
            .description(esc(&format!(
                "USB PD: {} • {} Source {} • {} Alt {}",
                if partner.supports_usb_power_delivery {
                    "Yes"
                } else {
                    "No"
                },
                partner.pd_source_pdos.len(),
                plural(partner.pd_source_pdos.len(), "PDO", "PDOs"),
                partner.alt_modes.len(),
                plural(partner.alt_modes.len(), "Mode", "Modes")
            )))
            .build();
        for pdo in &partner.pd_source_pdos {
            p_grp.add(&kv_row(&format!("Source PDO #{}", pdo.index), &pdo.summary));
        }
        for pdo in &partner.pd_sink_pdos {
            p_grp.add(&kv_row(&format!("Sink PDO #{}", pdo.index), &pdo.summary));
        }
        for am in &partner.alt_modes {
            let active = match am.active {
                Some(true) => "Active",
                Some(false) => "Inactive",
                None => "-",
            };
            p_grp.add(&kv_row(
                &format!("Alt Mode: {} (0x{})", am.svid_name, am.svid),
                &format!("State: {active} • VDO: {}", am.vdo.as_deref().unwrap_or("-")),
            ));
        }
        detail_box.append(&p_grp);
    }
}

fn render_thunderbolt_detail(detail_box: &GtkBox, tb: &ThunderboltDevice) {
    let title_str = match (&tb.vendor_name, &tb.device_name) {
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
                "Thunderbolt Domain".to_string()
            } else {
                "Thunderbolt Router".to_string()
            }
        });

    let hero = GtkBox::new(Orientation::Vertical, 8);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let title = Label::new(Some(&title_str));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("title-2");

    let mut badge_items = vec![pill_label(&gen_label, "speed-usb4")];
    if let Some(auth) = &tb.authorized {
        badge_items.push(if auth == "1" {
            pill_label("Authorized", "badge-connected")
        } else {
            pill_label("Unauthorized", "badge-warning")
        });
    }
    hero.append(&title);
    hero.append(&badge_wrap_box(badge_items));
    detail_box.append(&hero);

    let grp = adw::PreferencesGroup::builder()
        .title("Thunderbolt / USB4 Details")
        .build();
    if let (Some(rx), Some(lanes)) = (&tb.rx_speed, tb.rx_lanes) {
        grp.add(&kv_row(
            "RX Link",
            &format!("{rx} × {lanes} {}", plural(lanes as usize, "lane", "lanes")),
        ));
    }
    if let (Some(tx), Some(lanes)) = (&tb.tx_speed, tb.tx_lanes) {
        grp.add(&kv_row(
            "TX Link",
            &format!("{tx} × {lanes} {}", plural(lanes as usize, "lane", "lanes")),
        ));
    }
    if let Some(auth) = &tb.authorized {
        grp.add(&kv_row("Authorized", auth));
    }
    if let Some(sec) = &tb.security_level {
        grp.add(&kv_row("Security / State", sec));
    }
    if let Some(drv) = tb.raw_sysfs.get("driver") {
        grp.add(&kv_row_mono("Kernel Driver", drv));
    }
    if let Some(nvm) = &tb.nvm_version {
        grp.add(&kv_row_mono("NVM Firmware", nvm));
    }
    if let Some(uid) = &tb.unique_id {
        grp.add(&kv_row_mono("UUID", uid));
    }
    grp.add(&kv_row_mono("Sysfs Path", &tb.sysfs_path));
    detail_box.append(&grp);
}

fn render_controller_detail(detail_box: &GtkBox, ctrl: &UsbController) {
    let hero = GtkBox::new(Orientation::Vertical, 6);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let title = Label::new(Some(&ctrl.name));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("title-2");

    let mut badge_items = vec![pill_label(&ctrl.controller_type, "badge-info")];
    if let Some(drv) = &ctrl.driver {
        badge_items.push(pill_label(drv, "speed-low"));
    }
    hero.append(&title);
    hero.append(&badge_wrap_box(badge_items));
    detail_box.append(&hero);

    let grp = adw::PreferencesGroup::builder()
        .title("Host Controller Details")
        .build();
    grp.add(&kv_row_mono("PCI Address", &ctrl.pci_address));
    grp.add(&kv_row("Controller Type", &ctrl.controller_type));
    if let Some(v) = &ctrl.vendor_name {
        grp.add(&kv_row("PCI Vendor", v));
    }
    if let Some(d) = &ctrl.device_name {
        grp.add(&kv_row("PCI Device", d));
    }
    if let Some(drv) = &ctrl.driver {
        grp.add(&kv_row_mono("Kernel Driver", drv));
    }

    let occupied = ctrl
        .physical_ports
        .iter()
        .filter(|p| p.device.is_some())
        .count();
    let open = ctrl
        .physical_ports
        .iter()
        .filter(|p| p.device.is_none() && p.connect_type != "not used")
        .count();
    grp.add(&kv_row(
        "Physical Ports",
        &format!("{occupied} occupied • {open} open"),
    ));
    grp.add(&kv_row(
        "Logical Root Hubs",
        &format!(
            "{} root {}",
            ctrl.root_hubs.len(),
            plural(ctrl.root_hubs.len(), "hub", "hubs")
        ),
    ));
    detail_box.append(&grp);
}

fn render_device_detail(
    detail_box: &GtkBox,
    dev: &UsbDevice,
    phys: Option<&PhysicalUsbPort>,
    diags: &[Diagnostic],
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) {
    let hero = GtkBox::new(Orientation::Vertical, 8);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let title = Label::new(Some(&dev.display_name()));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("title-2");

    let location_part = phys
        .map(|p| format!(" • {}", p.display_label))
        .unwrap_or_default();
    let sub = Label::new(Some(&format!(
        "{}{location_part} • Bus {} Dev {}",
        dev.display_vendor(),
        dev.bus_num,
        dev.dev_num
    )));
    sub.set_xalign(0.0);
    sub.set_wrap(true);
    sub.add_css_class("dim-label");

    let mut badge_items = vec![speed_badge(dev.speed_tier)];
    if let Some(ma) = dev.max_power_ma {
        let watts = (ma as f64 * 5.0) / 1000.0;
        badge_items.push(pill_label(&format!("{ma} mA ({watts:.2}W)"), "badge-info"));
    }
    if dev.self_powered {
        badge_items.push(pill_label("Self-Powered", "badge-connected"));
    } else {
        badge_items.push(pill_label("Bus-Powered", "speed-low"));
    }

    hero.append(&title);
    hero.append(&sub);
    hero.append(&badge_wrap_box(badge_items));
    detail_box.append(&hero);

    let dev_diags: Vec<_> = diags.iter().filter(|d| d.target_id == dev.sys_name).collect();
    if !dev_diags.is_empty() {
        let dgrp = adw::PreferencesGroup::builder()
            .title("Diagnostics")
            .build();
        for d in dev_diags {
            let row = adw::ActionRow::builder()
                .title(esc(&d.title))
                .subtitle(esc(&format!("{} — {}", d.detail, d.recommendation)))
                .build();
            row.add_suffix(&severity_badge(d.severity));
            dgrp.add(&row);
        }
        detail_box.append(&dgrp);
    }

    let conn_grp = adw::PreferencesGroup::builder()
        .title(esc("Connection, Speed & Power"))
        .build();
    conn_grp.add(&kv_row("Negotiated Speed", &dev.speed_label));
    if let Some(p) = phys {
        let socket_row = kv_row("Physical Port", &p.display_label);
        socket_row.add_suffix(&rename_port_button(
            p.storage_key.clone(),
            p.default_label.clone(),
            p.nickname.clone(),
            Rc::clone(on_rename_port),
        ));
        conn_grp.add(&socket_row);

        add_port_speed_and_power_rows(&conn_grp, p, "Not yet verified");

        let logical_pair = match (&p.usb3_port_id, &p.usb2_port_id) {
            (Some(u3), Some(u2)) => format!("{u3} (USB 3.x) / {u2} (USB 2.0)"),
            (Some(u3), None) => u3.clone(),
            (None, Some(u2)) => u2.clone(),
            (None, None) => p.id.clone(),
        };
        let logical_label = if p.usb3_port_id.is_some() && p.usb2_port_id.is_some() {
            "Logical Ports"
        } else {
            "Logical Port"
        };
        let logical_row = kv_row_mono(logical_label, &logical_pair);
        logical_row.add_suffix(&info_button("Paired Logical Ports", INFO_PAIRED_PORTS));
        conn_grp.add(&logical_row);
    }
    if let Some(bos_max) = dev.bos_max_speed_mbps {
        let label = if bos_max >= 10000 {
            "10+ Gbps (SuperSpeedPlus)"
        } else if bos_max >= 5000 {
            "5 Gbps (SuperSpeed)"
        } else {
            "480 Mbps"
        };
        conn_grp.add(&kv_row("Device Max Speed (BOS)", label));
    }
    if let (Some(rx), Some(tx)) = (dev.rx_lanes, dev.tx_lanes) {
        conn_grp.add(&kv_row("Link Lanes", &format!("{rx} RX / {tx} TX")));
    }
    if let Some(ma) = dev.max_power_ma {
        let watts = (ma as f64 * 5.0) / 1000.0;
        conn_grp.add(&kv_row(
            "Requested Power (bMaxPower)",
            &format!("{ma} mA ({watts:.2} W @ 5V)"),
        ));
    }
    conn_grp.add(&kv_row(
        "Power Source",
        if dev.self_powered {
            "Self-Powered"
        } else {
            "Bus-Powered"
        },
    ));
    if let Some(v) = &dev.usb_version {
        conn_grp.add(&kv_row("USB Specification", &format!("USB {}", v.trim())));
    }
    detail_box.append(&conn_grp);

    let id_grp = adw::PreferencesGroup::builder()
        .title(esc("Identity & Hardware"))
        .build();
    id_grp.add(&kv_row_mono(
        "Vendor : Product ID",
        &format!("{}:{}", dev.vendor_id, dev.product_id),
    ));
    if let Some(m) = &dev.manufacturer {
        id_grp.add(&kv_row("Manufacturer", m));
    } else if let Some(vn) = &dev.vendor_name {
        id_grp.add(&kv_row("Vendor (usb.ids)", vn));
    }
    if let Some(p) = &dev.product {
        id_grp.add(&kv_row("Product", p));
    } else if let Some(pn) = &dev.product_name {
        id_grp.add(&kv_row("Product (usb.ids)", pn));
    }
    if let Some(s) = &dev.serial {
        id_grp.add(&kv_row_mono("Serial Number", s));
    }
    id_grp.add(&kv_row(
        "Device Class",
        &format!(
            "{} (0x{:02x} / 0x{:02x} / 0x{:02x})",
            dev.class_name, dev.device_class, dev.device_subclass, dev.device_protocol
        ),
    ));
    if let Some(drv) = &dev.driver {
        id_grp.add(&kv_row_mono("Kernel Driver", drv));
    }
    if let Some(rem) = &dev.removable {
        id_grp.add(&kv_row("Removable", rem));
    }
    if let Some(bcd) = &dev.bcd_device {
        id_grp.add(&kv_row_mono("Firmware / Revision (bcdDevice)", bcd));
    }
    if let Some(auth) = dev.authorized {
        id_grp.add(&kv_row(
            "Authorized",
            if auth { "Yes" } else { "No (Blocked)" },
        ));
    }
    id_grp.add(&kv_row_mono(
        "Topology Path",
        &format!(
            "Bus {:03} Dev {:03} • DevPath {} • {}",
            dev.bus_num, dev.dev_num, dev.devpath, dev.sys_name
        ),
    ));
    detail_box.append(&id_grp);

    if !dev.interfaces.is_empty() {
        let if_grp = adw::PreferencesGroup::builder()
            .title(esc(&format!(
                "Interfaces & Endpoints ({})",
                dev.interfaces.len()
            )))
            .build();
        for iface in &dev.interfaces {
            let drv = iface
                .driver
                .as_deref()
                .unwrap_or("No kernel driver bound");
            let title = match &iface.description {
                Some(desc) => format!(
                    "Interface #{} — {} ({desc})",
                    iface.interface_number, iface.class_name
                ),
                None => format!("Interface #{} — {}", iface.interface_number, iface.class_name),
            };
            let exp = adw::ExpanderRow::builder()
                .title(esc(&title))
                .subtitle(esc(&format!(
                    "{} • Driver: {drv} • {} {}",
                    iface.sys_name,
                    iface.endpoints.len(),
                    plural(iface.endpoints.len(), "endpoint", "endpoints")
                )))
                .build();

            exp.add_row(&kv_row_mono(
                "Class / SubClass / Protocol",
                &format!(
                    "0x{:02x} / 0x{:02x} / 0x{:02x} (Alt {})",
                    iface.interface_class,
                    iface.interface_subclass,
                    iface.interface_protocol,
                    iface.alternate_setting
                ),
            ));
            if !iface.device_nodes.is_empty() {
                exp.add_row(&kv_row_mono("Device Nodes", &iface.device_nodes.join(", ")));
            }
            for ep in &iface.endpoints {
                exp.add_row(&kv_row_mono(
                    &format!("Endpoint {} ({} {})", ep.address, ep.direction, ep.transfer_type),
                    &format!("MaxPacket {}B • Interval {}", ep.max_packet_size, ep.interval),
                ));
            }
            if_grp.add(&exp);
        }
        detail_box.append(&if_grp);
    }

    let pm_grp = adw::PreferencesGroup::builder()
        .title(esc("Runtime Power Management & Telemetry"))
        .build();
    if let Some(st) = &dev.runtime_pm_status {
        pm_grp.add(&kv_row("Runtime PM Status", st));
    }
    if let Some(ctrl) = &dev.runtime_pm_control {
        pm_grp.add(&kv_row("Runtime PM Control", ctrl));
    }
    if let Some(delay) = &dev.autosuspend_delay_ms {
        pm_grp.add(&kv_row("Autosuspend Delay", &format!("{delay} ms")));
    }
    pm_grp.add(&kv_row(
        "Remote Wakeup Capability",
        if dev.remote_wakeup { "Supported" } else { "No" },
    ));
    if let Some(wu) = &dev.wakeup_enabled {
        pm_grp.add(&kv_row("Wakeup Policy", wu));
    }
    if let Some(active) = dev.active_duration_ms {
        pm_grp.add(&kv_row("Active Duration", &format_duration_ms(active)));
    }
    if let Some(conn) = dev.connected_duration_ms {
        pm_grp.add(&kv_row("Connected Duration", &format_duration_ms(conn)));
    }
    if let Some(ltm) = dev.ltm_capable {
        pm_grp.add(&kv_row(
            "Latency Tolerance Messaging (LTM)",
            if ltm { "Supported" } else { "No" },
        ));
    }
    if let Some(ep0) = dev.max_packet_size_0 {
        pm_grp.add(&kv_row("EP0 Max Packet Size", &format!("{ep0} bytes")));
    }
    if let Some(urbs) = dev.urbnum {
        pm_grp.add(&kv_row_mono("Total URBs Processed", &urbs.to_string()));
    }
    detail_box.append(&pm_grp);

    if !dev.ports.is_empty() {
        let occupied = dev.ports.iter().filter(|p| p.device.is_some()).count();
        let empty = dev.ports.len() - occupied;
        let port_grp = adw::PreferencesGroup::builder()
            .title(esc(&format!(
                "Downstream Ports ({occupied} occupied, {empty} empty)"
            )))
            .build();
        for p in &dev.ports {
            let (title, sub, badge) = if let Some(child) = &p.device {
                (
                    format!("Port {} — {}", p.port_number, child.display_name()),
                    format!("{} • {}", p.id, child.speed_label),
                    speed_badge(child.speed_tier),
                )
            } else {
                (
                    format!("Port {} — Empty", p.port_number),
                    format!("{} ({})", p.id, p.connect_type),
                    pill_label("Empty", "badge-empty"),
                )
            };
            let r = adw::ActionRow::builder()
                .title(esc(&title))
                .subtitle(esc(&sub))
                .build();
            r.add_suffix(&badge);
            port_grp.add(&r);
        }
        detail_box.append(&port_grp);
    }

    let raw_grp = adw::PreferencesGroup::builder()
        .title("Low-Level Inspection")
        .build();
    if !dev.descriptor_summary.is_empty() {
        let desc_exp = adw::ExpanderRow::builder()
            .title(esc(&format!(
                "Parsed USB Descriptors ({} bytes)",
                dev.descriptor_bytes_len
            )))
            .subtitle("Decoded from binary sysfs descriptors")
            .build();
        for line in &dev.descriptor_summary {
            let r = adw::ActionRow::builder().title(esc(line)).build();
            r.add_css_class("monospace-value");
            desc_exp.add_row(&r);
        }
        raw_grp.add(&desc_exp);
    }

    let sysfs_exp = adw::ExpanderRow::builder()
        .title(esc(&format!("Raw Sysfs Attributes ({})", dev.raw_sysfs.len())))
        .subtitle("Read directly from Linux sysfs")
        .build();
    sysfs_exp.add_row(&kv_row_mono("Sysfs Path", &dev.sysfs_path));
    for (k, v) in &dev.raw_sysfs {
        sysfs_exp.add_row(&kv_row_mono(k, v));
    }
    raw_grp.add(&sysfs_exp);
    detail_box.append(&raw_grp);
}

fn render_empty_phys_port_detail(
    detail_box: &GtkBox,
    port: &PhysicalUsbPort,
    diags: &[Diagnostic],
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) {
    let hero = GtkBox::new(Orientation::Vertical, 6);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let title = Label::new(Some(&port.display_label));
    title.set_xalign(0.0);
    title.add_css_class("title-2");

    let mut badge_items = vec![pill_label("EMPTY", "badge-empty")];
    if let Some(v) = port.verified_max_speed_mbps {
        let (tier, _) = SpeedTier::from_mbps(Some(v), None);
        badge_items.push(pill_label(
            &format!("Verified {}", tier.short_badge()),
            "badge-connected",
        ));
    } else {
        badge_items.push(speed_badge(port.max_speed_tier));
    }
    badge_items.push(pill_label(&port.connect_type, "badge-info"));

    hero.append(&title);
    hero.append(&badge_wrap_box(badge_items));
    detail_box.append(&hero);

    let port_diags: Vec<_> = diags
        .iter()
        .filter(|d| {
            d.target_id == port.id
                || port.usb2_port_id.as_deref() == Some(d.target_id.as_str())
                || port.usb3_port_id.as_deref() == Some(d.target_id.as_str())
        })
        .collect();
    if !port_diags.is_empty() {
        let dgrp = adw::PreferencesGroup::builder()
            .title("Diagnostics")
            .build();
        for d in port_diags {
            let row = adw::ActionRow::builder()
                .title(esc(&d.title))
                .subtitle(esc(&d.detail))
                .build();
            row.add_suffix(&severity_badge(d.severity));
            dgrp.add(&row);
        }
        detail_box.append(&dgrp);
    }

    let grp = adw::PreferencesGroup::builder()
        .title("Physical Socket Capabilities")
        .build();

    let name_row = kv_row(
        "Port Label",
        port.nickname.as_deref().unwrap_or(&port.default_label),
    );
    name_row.add_suffix(&rename_port_button(
        port.storage_key.clone(),
        port.default_label.clone(),
        port.nickname.clone(),
        Rc::clone(on_rename_port),
    ));
    grp.add(&name_row);

    add_port_speed_and_power_rows(&grp, port, "Unverified (plug in a device to test)");

    grp.add(&kv_row("Connect Type", &port.connect_type));
    if let Some(loc) = &port.physical_location {
        let loc_row = kv_row("ACPI Physical Location", &loc.describe());
        loc_row.add_suffix(&info_button(
            "ACPI Physical Location",
            "Motherboard firmware often reports generic ACPI _PLD locations (for example, marking multiple rear or header ports identically). Use the edit button on Port Label above to assign your own friendly name.",
        ));
        grp.add(&loc_row);
    }
    if let Some(st) = &port.state {
        grp.add(&kv_row("Port State", st));
    }
    grp.add(&kv_row(
        "Over-Current Fault Count",
        &port.over_current_count.to_string(),
    ));
    if let Some(u3) = &port.usb3_port_id {
        let u3_row = kv_row_mono("USB 3.x Logical Port", u3);
        u3_row.add_suffix(&info_button("Paired Logical Ports", INFO_PAIRED_PORTS));
        grp.add(&u3_row);
    }
    if let Some(u2) = &port.usb2_port_id {
        grp.add(&kv_row_mono("USB 2.0 Logical Port", u2));
    }
    if let Some(raw_loc) = &port.location_raw {
        grp.add(&kv_row_mono("ACPI Location Cookie", raw_loc));
    }
    grp.add(&kv_row_mono("Sysfs Path", &port.sysfs_path));

    detail_box.append(&grp);
}

fn render_empty_hub_port_detail(detail_box: &GtkBox, port: &UsbPort, diags: &[Diagnostic]) {
    let hero = GtkBox::new(Orientation::Vertical, 6);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let title = Label::new(Some(&format!("Empty Hub Port {}", port.port_number)));
    title.set_xalign(0.0);
    title.add_css_class("title-2");

    let badges = badge_wrap_box([
        pill_label("EMPTY", "badge-empty"),
        pill_label(&port.connect_type, "badge-info"),
    ]);

    hero.append(&title);
    hero.append(&badges);
    detail_box.append(&hero);

    let port_diags: Vec<_> = diags.iter().filter(|d| d.target_id == port.id).collect();
    if !port_diags.is_empty() {
        let dgrp = adw::PreferencesGroup::builder()
            .title("Diagnostics")
            .build();
        for d in port_diags {
            let row = adw::ActionRow::builder()
                .title(esc(&d.title))
                .subtitle(esc(&d.detail))
                .build();
            row.add_suffix(&severity_badge(d.severity));
            dgrp.add(&row);
        }
        detail_box.append(&dgrp);
    }

    let grp = adw::PreferencesGroup::builder()
        .title("Hub Port Metadata")
        .build();
    grp.add(&kv_row_mono("Port ID", &port.id));
    let parent_row = kv_row_mono("Parent Hub", &port.hub_sys_name);
    parent_row.add_suffix(&info_button(
        "External Hub Port",
        "This is an open downstream port on an external USB hub connected to your computer.",
    ));
    grp.add(&parent_row);
    grp.add(&kv_row("Connect Type", &port.connect_type));
    if let Some(st) = &port.state {
        grp.add(&kv_row("Port State", st));
    }
    if let Some(oc) = port.over_current_count {
        grp.add(&kv_row("Over-Current Fault Count", &oc.to_string()));
    }
    grp.add(&kv_row_mono("Sysfs Path", &port.sysfs_path));
    detail_box.append(&grp);
}
