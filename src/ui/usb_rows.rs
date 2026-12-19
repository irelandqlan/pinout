use crate::backend::model::{
    PhysicalUsbPort, SpeedTier, ThunderboltDevice, TypeCPort, UsbController, UsbDevice, UsbPort,
};
use crate::ui::helpers::{pill_label, speed_badge};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Image, Label, ListBoxRow, Orientation};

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

pub fn build_controller_row(ctrl: &UsbController) -> ListBoxRow {
    let row = ListBoxRow::new();
    let bx = GtkBox::new(Orientation::Vertical, 2);
    bx.set_margin_top(10);
    bx.set_margin_bottom(6);
    bx.set_margin_start(6);
    bx.set_margin_end(6);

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
        "{} • {} used, {} open • {}",
        ctrl.controller_type, occupied, open, ctrl.pci_address
    )));
    sub.set_xalign(0.0);
    sub.add_css_class("caption");
    sub.add_css_class("dim-label");

    bx.append(&title);
    bx.append(&sub);
    row.set_child(Some(&bx));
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
        format!(
            "{} • {}:{}{power_str}",
            dev.sys_name, dev.vendor_id, dev.product_id
        )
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
        hbox.append(&pill_label("!", "badge-warning"));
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
    let sub = Label::new(Some(&format!("Empty • {} • {speed_hint}", port.connect_type)));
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

    let text_box = GtkBox::new(Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let title = Label::new(Some(&format!("USB-C {}", port.name)));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let sub_text = if port.partner.is_some() {
        let mode = port.power_operation_mode.as_deref().unwrap_or("Connected");
        if let Some(w) = port.power_supply.as_ref().and_then(|ps| ps.power_now_w) {
            format!("USB-C PD • {w:.1} W • {mode}")
        } else {
            format!("USB-C • {mode}")
        }
    } else {
        "USB-C • Empty".to_string()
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

    let tb_icon = Image::from_icon_name("thunderbolt-symbolic");
    tb_icon.add_css_class("dim-label");
    hbox.append(&tb_icon);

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
