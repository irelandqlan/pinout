use crate::backend::model::{DiagnosticSeverity, SpeedTier};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, Entry, FlowBox, FlowBoxChild, Label, ListBox, Orientation,
    SelectionMode,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

/// Escape text for Libadwaita widgets that parse Pango markup (ActionRow, ExpanderRow, PreferencesGroup).
pub fn esc(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

pub fn pill_label(text: &str, css_class: &str) -> Label {
    let lbl = Label::new(Some(text));
    lbl.add_css_class("pill-badge");
    lbl.add_css_class(css_class);
    lbl.set_valign(Align::Center);
    lbl
}

pub fn speed_badge(tier: SpeedTier) -> Label {
    let cls = match tier {
        SpeedTier::Usb4 => "speed-usb4",
        SpeedTier::Super20G => "speed-20g",
        SpeedTier::Super10G => "speed-10g",
        SpeedTier::Super5G => "speed-5g",
        SpeedTier::High => "speed-high",
        SpeedTier::Full | SpeedTier::Low | SpeedTier::Unknown => "speed-low",
    };
    pill_label(tier.short_badge(), cls)
}

pub fn severity_badge(sev: DiagnosticSeverity) -> Label {
    match sev {
        DiagnosticSeverity::Critical => pill_label("CRITICAL", "badge-critical"),
        DiagnosticSeverity::Warning => pill_label("WARNING", "badge-warning"),
        DiagnosticSeverity::Info => pill_label("INFO", "badge-info"),
    }
}

pub fn kv_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(&esc(title))
        .subtitle(&esc(value))
        .subtitle_selectable(true)
        .build();
    row.add_css_class("property");
    row
}

pub fn kv_row_mono(title: &str, value: &str) -> adw::ActionRow {
    let markup = format!("<span font_family=\"monospace\">{}</span>", esc(value));
    let row = adw::ActionRow::builder()
        .title(&esc(title))
        .subtitle(&markup)
        .subtitle_selectable(true)
        .build();
    row.add_css_class("property");
    row
}

/// Non-interactive wrapping badge container so hero pills wrap cleanly on narrow windows
/// without pushing `AdwToolbarView` wider than the window.
pub fn badge_wrap_box(badges: impl IntoIterator<Item = Label>) -> FlowBox {
    let flow = FlowBox::builder()
        .homogeneous(false)
        .selection_mode(SelectionMode::None)
        .activate_on_single_click(false)
        .min_children_per_line(1)
        .max_children_per_line(12)
        .column_spacing(6)
        .row_spacing(6)
        .build();
    for badge in badges {
        let child = FlowBoxChild::builder()
            .child(&badge)
            .focusable(false)
            .can_target(false)
            .build();
        flow.insert(&child, -1);
    }
    flow
}

/// Symbolic info icon button (`dialog-information-symbolic`) for the right side of a row.
/// Clicking opens a native `AdwAlertDialog` explaining the row's value in plain English.
pub fn info_button(heading: &str, body: &str) -> Button {
    let btn = Button::builder()
        .icon_name("dialog-information-symbolic")
        .tooltip_text("More information")
        .valign(Align::Center)
        .build();
    btn.add_css_class("flat");
    btn.add_css_class("circular");

    let heading_owned = heading.to_string();
    let body_owned = body.to_string();
    btn.connect_clicked(move |b| {
        let dialog = adw::AlertDialog::builder()
            .heading(&heading_owned)
            .body(&body_owned)
            .build();
        dialog.add_response("close", "Close");
        dialog.set_default_response(Some("close"));
        dialog.set_close_response("close");
        dialog.present(Some(b));
    });
    btn
}

/// Symbolic edit icon button (`document-edit-symbolic`) that opens a native `AdwAlertDialog`
/// to set or clear a persistent custom nickname for a physical USB port.
pub fn rename_port_button(
    storage_key: String,
    default_label: String,
    current_nickname: Option<String>,
    on_saved: Rc<dyn Fn(String, Option<String>)>,
) -> Button {
    let btn = Button::builder()
        .icon_name("document-edit-symbolic")
        .tooltip_text("Rename physical port")
        .valign(Align::Center)
        .build();
    btn.add_css_class("flat");
    btn.add_css_class("circular");

    btn.connect_clicked(move |b| {
        let entry = Entry::builder()
            .placeholder_text(&format!("e.g. Rear Teal USB-A ({default_label})"))
            .text(current_nickname.as_deref().unwrap_or(""))
            .activates_default(true)
            .build();

        let dialog = adw::AlertDialog::builder()
            .heading("Rename Physical Port")
            .body(&format!(
                "Set a custom label for {default_label}. Leave blank to restore the default name."
            ))
            .extra_child(&entry)
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("save", "Save");
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");

        let key_c = storage_key.clone();
        let cb_c = Rc::clone(&on_saved);
        let entry_c = entry.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "save" {
                let text = entry_c.text().trim().to_string();
                let nick = if text.is_empty() { None } else { Some(text) };
                cb_c(key_c.clone(), nick);
            }
        });

        dialog.present(Some(b));
    });
    btn
}

pub fn stat_card(title: &str, value: &str, subtitle: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 4);
    card.add_css_class("card");
    card.add_css_class("card-padded");
    card.set_hexpand(true);

    let t = Label::new(Some(title));
    t.add_css_class("caption-heading");
    t.add_css_class("dim-label");
    t.set_xalign(0.0);

    let v = Label::new(Some(value));
    v.add_css_class("title-1");
    v.add_css_class("numeric");
    v.set_xalign(0.0);

    let s = Label::new(Some(subtitle));
    s.add_css_class("caption");
    s.add_css_class("dim-label");
    s.set_xalign(0.0);
    s.set_wrap(true);

    card.append(&t);
    card.append(&v);
    card.append(&s);
    card
}

pub fn clear_box(container: &GtkBox) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn clear_listbox(list: &ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

pub fn format_duration_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let mins = secs / 60;
    let hrs = mins / 60;
    if hrs > 0 {
        format!("{}h {}m {}s", hrs, mins % 60, secs % 60)
    } else if mins > 0 {
        format!("{}m {}s", mins, secs % 60)
    } else {
        format!("{secs}s")
    }
}
