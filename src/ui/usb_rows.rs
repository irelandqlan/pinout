use crate::backend::model::{
    PhysicalUsbPort, SpeedTier, ThunderboltDevice, TypeCPort, UsbController, UsbDevice, UsbPort,
};
use crate::ui::helpers::{pill_label, speed_badge};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Image, Label, ListBoxRow, Orientation, Separator};

pub fn typec_matches_query(port: &TypeCPort, q: &str) -> bool {
    q.is_empty()
        || port.name.to_ascii_lowercase().contains(q)
        || "usb-c".contains(q)
        || "typec".contains(q)
        || port
            .power_operation_mode
            .as_deref()
            .is_some_and(|m| m.to_ascii_lowercase().contains(q))
}

pub fn thunderbolt_matches_query(tb: &ThunderboltDevice, q: &str) -> bool {
    q.is_empty()
        || tb.sys_name.to_ascii_lowercase().contains(q)
        || "thunderbolt".contains(q)
        || "usb4".contains(q)
        || tb
            .device_name
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().contains(q))
        || tb
            .vendor_name
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().contains(q))
}

pub fn device_matches_query(dev: &UsbDevice, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let vid_pid = format!("{}:{}", dev.vendor_id, dev.product_id);
    dev.display_name().to_ascii_lowercase().contains(q)
        || dev.display_vendor().to_ascii_lowercase().contains(q)
        || dev.sys_name.to_ascii_lowercase().contains(q)
        || vid_pid.to_ascii_lowercase().contains(q)
        || dev
            .serial
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains(q))
        || dev.interfaces.iter().any(|i| {
            i.driver
                .as_deref()
                .is_some_and(|d| d.to_ascii_lowercase().contains(q))
                || i.class_name.to_ascii_lowercase().contains(q)
        })
}

pub fn phys_port_matches_query(port: &PhysicalUsbPort, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    port.id.to_ascii_lowercase().contains(q)
        || port.display_label.to_ascii_lowercase().contains(q)
        || port.connect_type.to_ascii_lowercase().contains(q)
        || port
            .usb2_port_id
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains(q))
        || port
            .usb3_port_id
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains(q))
}

pub fn hub_port_matches_query(port: &UsbPort, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    port.id.to_ascii_lowercase().contains(q) || port.connect_type.to_ascii_lowercase().contains(q)
}

fn row_icon(icon_name: &str) -> Image {
    let img = Image::from_icon_name(icon_name);
    img.add_css_class("dim-label");
    img
}

fn device_icon_name(dev: &UsbDevice) -> &'static str {
    if dev.is_hub {
        return "usb-disk-symbolic";
    }
    let class_icon = |cls: u8, sub: u8, proto: u8| -> Option<&'static str> {
        match (cls, sub, proto) {
            (0x01, _, _) => Some("audio-card-symbolic"),
            (0x03, 0x01, 0x01) => Some("input-keyboard-symbolic"),
            (0x03, 0x01, 0x02) => Some("input-mouse-symbolic"),
            (0x06, _, _) | (0x0e, _, _) => Some("camera-web-symbolic"),
            (0x08, _, _) => Some("drive-harddisk-symbolic"),
            (0x02, 0x06, _) | (0x02, 0x0d, _) => Some("network-wired-symbolic"),
            (0xe0, 0x01, 0x01) => Some("bluetooth-symbolic"),
            _ => None,
        }
    };
    if let Some(name) = class_icon(dev.device_class, dev.device_subclass, dev.device_protocol) {
        return name;
    }
    for iface in &dev.interfaces {
        if let Some(name) = class_icon(
            iface.interface_class,
            iface.interface_subclass,
            iface.interface_protocol,
        ) {
            return name;
        }
    }
    "usb-disk-symbolic"
}

fn format_typec_mode(mode: &str) -> &str {
    match mode {
        "usb_power_delivery" => "Power Delivery",
        "default" => "Default",
        other => other,
    }
}

pub fn build_controller_row(ctrl: &UsbController, show_separator: bool) -> ListBoxRow {
    let row = ListBoxRow::new();
    let outer = GtkBox::new(Orientation::Vertical, 0);

    if show_separator {
        let sep = Separator::new(Orientation::Horizontal);
        sep.set_margin_top(6);
        sep.set_margin_bottom(4);
        sep.set_margin_start(12);
        sep.set_margin_end(8);
        outer.append(&sep);
    }

    let bx = GtkBox::new(Orientation::Vertical, 2);
    bx.set_margin_top(if show_separator { 6 } else { 10 });
    bx.set_margin_bottom(6);
    bx.set_margin_start(12);
    bx.set_margin_end(8);

    let title = Label::new(Some(&ctrl.name));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    title.add_css_class("heading");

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

    let sub = Label::new(Some(&format!(
        "{} • {} used, {} open",
        ctrl.controller_type, occupied, open
    )));
    sub.set_xalign(0.0);
    sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    bx.append(&title);
    bx.append(&sub);
    outer.append(&bx);
    row.set_child(Some(&outer));
    row
}

pub fn build_device_row(
    dev: &UsbDevice,
    phys: Option<&PhysicalUsbPort>,
    depth: usize,
    has_diag: bool,
) -> ListBoxRow {
    let row = ListBoxRow::new();
    let hbox = GtkBox::new(Orientation::Horizontal, 8);
    hbox.set_margin_top(6);
    hbox.set_margin_bottom(6);
    hbox.set_margin_start((12 + depth.min(4) * 14) as i32);
    hbox.set_margin_end(8);

    hbox.append(&row_icon(device_icon_name(dev)));

    let text_box = GtkBox::new(Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let prefix = if dev.is_root_hub {
        "Root Hub • "
    } else if dev.is_hub {
        "Hub • "
    } else {
        ""
    };
    let title = Label::new(Some(&format!("{prefix}{}", dev.display_name())));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    if dev.is_root_hub {
        title.add_css_class("dim-label");
    }

    let power_str = dev
        .max_power_ma
        .map(|m| format!(" • {m} mA"))
        .unwrap_or_default();
    let sub_text = if let Some(p) = phys {
        format!("{}{power_str}", p.display_label)
    } else {
        format!("{}{power_str}", dev.sys_name)
    };
    let sub = Label::new(Some(&sub_text));
    sub.set_xalign(0.0);
    sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    text_box.append(&title);
    text_box.append(&sub);
    hbox.append(&text_box);

    if has_diag {
        let warn = Image::from_icon_name("dialog-warning-symbolic");
        warn.add_css_class("warning");
        warn.set_tooltip_text(Some("Has diagnostic warning"));
        hbox.append(&warn);
    }
    hbox.append(&speed_badge(dev.speed_tier));

    row.set_child(Some(&hbox));
    row
}

pub fn build_empty_phys_port_row(port: &PhysicalUsbPort) -> ListBoxRow {
    let row = ListBoxRow::new();
    let hbox = GtkBox::new(Orientation::Horizontal, 8);
    hbox.set_margin_top(5);
    hbox.set_margin_bottom(5);
    hbox.set_margin_start(12);
    hbox.set_margin_end(8);

    hbox.append(&row_icon("usb-disk-symbolic"));

    let text_box = GtkBox::new(Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let title = Label::new(Some(&port.display_label));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    title.add_css_class("dim-label");

    let speed_hint = if let Some(v) = port.verified_max_speed_mbps {
        let (tier, _) = SpeedTier::from_mbps(Some(v), None);
        format!("verified {}", tier.short_badge())
    } else {
        format!("ctrl max {}", port.max_speed_tier.short_badge())
    };
    let sub = Label::new(Some(&format!("{} • {speed_hint}", port.connect_type)));
    sub.set_xalign(0.0);
    sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    text_box.append(&title);
    text_box.append(&sub);
    hbox.append(&text_box);
    hbox.append(&pill_label("Empty", "badge-empty"));

    row.set_child(Some(&hbox));
    row
}

pub fn build_empty_hub_port_row(port: &UsbPort, depth: usize) -> ListBoxRow {
    let row = ListBoxRow::new();
    let hbox = GtkBox::new(Orientation::Horizontal, 8);
    hbox.set_margin_top(5);
    hbox.set_margin_bottom(5);
    hbox.set_margin_start((12 + depth.min(4) * 14) as i32);
    hbox.set_margin_end(8);

    hbox.append(&row_icon("usb-disk-symbolic"));

    let text_box = GtkBox::new(Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let title = Label::new(Some(&format!("Hub Port {}", port.port_number)));
    title.set_xalign(0.0);
    title.add_css_class("dim-label");

    let sub = Label::new(Some(&format!("{} • {}", port.id, port.connect_type)));
    sub.set_xalign(0.0);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    text_box.append(&title);
    text_box.append(&sub);
    hbox.append(&text_box);
    hbox.append(&pill_label("Empty", "badge-empty"));

    row.set_child(Some(&hbox));
    row
}

pub fn build_typec_row(port: &TypeCPort) -> ListBoxRow {
    let row = ListBoxRow::new();
    let hbox = GtkBox::new(Orientation::Horizontal, 8);
    hbox.set_margin_top(7);
    hbox.set_margin_bottom(7);
    hbox.set_margin_start(12);
    hbox.set_margin_end(8);

    hbox.append(&row_icon("usb-disk-symbolic"));

    let text_box = GtkBox::new(Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let title = Label::new(Some(&format!("USB-C {}", port.name)));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let sub_text = if port.partner.is_some() {
        let mode = port
            .power_operation_mode
            .as_deref()
            .map(format_typec_mode)
            .unwrap_or("Connected");
        format!("{mode} • Active")
    } else {
        "Unplugged".to_string()
    };
    let sub = Label::new(Some(&sub_text));
    sub.set_xalign(0.0);
    sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    text_box.append(&title);
    text_box.append(&sub);
    hbox.append(&text_box);

    if let Some(w) = port.power_supply.as_ref().and_then(|ps| ps.power_now_w) {
        hbox.append(&pill_label(&format!("{w:.0}W"), "badge-connected"));
    } else if port.partner.is_some() {
        hbox.append(&pill_label("PD", "badge-connected"));
    } else {
        hbox.append(&pill_label("Empty", "badge-empty"));
    }

    row.set_child(Some(&hbox));
    row
}

pub fn build_thunderbolt_row(tb: &ThunderboltDevice) -> ListBoxRow {
    let row = ListBoxRow::new();
    let hbox = GtkBox::new(Orientation::Horizontal, 8);
    hbox.set_margin_top(7);
    hbox.set_margin_bottom(7);
    hbox.set_margin_start(12);
    hbox.set_margin_end(8);

    hbox.append(&row_icon("thunderbolt-symbolic"));

    let text_box = GtkBox::new(Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let title_str = match (&tb.vendor_name, &tb.device_name) {
        (Some(v), Some(d)) => format!("{v} {d}"),
        (None, Some(d)) => d.clone(),
        _ => tb.sys_name.clone(),
    };
    let title = Label::new(Some(&title_str));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let sub = Label::new(Some(&format!(
        "Thunderbolt • {}",
        tb.security_level.as_deref().unwrap_or(&tb.sys_name)
    )));
    sub.set_xalign(0.0);
    sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    text_box.append(&title);
    text_box.append(&sub);
    hbox.append(&text_box);

    let badge = tb
        .generation
        .map(|g| {
            if g >= 4 {
                "USB4".to_string()
            } else {
                format!("TB{g}")
            }
        })
        .unwrap_or_else(|| "TB".to_string());
    hbox.append(&pill_label(&badge, "speed-usb4"));

    row.set_child(Some(&hbox));
    row
}
