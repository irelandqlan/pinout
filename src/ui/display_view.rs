use crate::backend::model::{DisplayPort, SystemSnapshot, plural};
use crate::ui::helpers::{
    badge_wrap_box, clear_box, clear_listbox, esc, kv_row, kv_row_mono, pill_label,
    rename_port_button,
};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Label, ListBox, ListBoxRow, Orientation, PolicyType, ScrolledWindow,
    SelectionMode,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct DisplayView {
    pub widget: adw::NavigationSplitView,
    pub content_page: adw::NavigationPage,
    list: ListBox,
    detail_box: GtkBox,
    selected_id: Rc<RefCell<Option<String>>>,
    snapshot: Rc<RefCell<Option<Rc<SystemSnapshot>>>>,
}

impl DisplayView {
    pub fn new(on_rename_port: impl Fn(String, Option<String>) + 'static) -> Self {
        let on_rename_port: Rc<dyn Fn(String, Option<String>)> = Rc::new(on_rename_port);
        let split_view = adw::NavigationSplitView::builder()
            .min_sidebar_width(240.0)
            .max_sidebar_width(360.0)
            .sidebar_width_fraction(0.33)
            .build();
        split_view.add_css_class("flat-split");

        let list = ListBox::builder()
            .selection_mode(SelectionMode::Single)
            .activate_on_single_click(true)
            .build();
        list.add_css_class("navigation-sidebar");

        // Flush GNOME HIG sidebar: .navigation-sidebar already supplies native 6px padding
        let list_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();

        let sidebar_page = adw::NavigationPage::builder()
            .title("Displays")
            .child(&list_scroll)
            .build();

        let detail_box = GtkBox::new(Orientation::Vertical, 16);
        detail_box.set_margin_top(16);
        detail_box.set_margin_bottom(24);
        detail_box.set_margin_start(16);
        detail_box.set_margin_end(16);

        let detail_clamp = adw::Clamp::builder()
            .maximum_size(900)
            .tightening_threshold(520)
            .child(&detail_box)
            .build();

        let detail_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .hexpand(true)
            .vexpand(true)
            .child(&detail_clamp)
            .build();

        let content_page = adw::NavigationPage::builder()
            .title("Display Details")
            .child(&detail_scroll)
            .build();

        split_view.set_sidebar(Some(&sidebar_page));
        split_view.set_content(Some(&content_page));

        let selected_id: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let snapshot: Rc<RefCell<Option<Rc<SystemSnapshot>>>> = Rc::new(RefCell::new(None));

        {
            let snap_ref = Rc::clone(&snapshot);
            let sel_ref = Rc::clone(&selected_id);
            let detail_ref = detail_box.clone();
            let content_page_ref = content_page.clone();
            let rename_ref = Rc::clone(&on_rename_port);
            list.connect_row_selected(move |_, row| {
                let Some(row) = row else {
                    return;
                };
                let idx = row.index();
                if idx < 0 {
                    return;
                }
                if let Some(snap) = snap_ref.borrow().as_deref()
                    && let Some(port) = snap.display_ports.get(idx as usize)
                {
                    *sel_ref.borrow_mut() = Some(port.id.clone());
                    let title = port
                        .nickname
                        .as_deref()
                        .unwrap_or(&port.connector_name);
                    content_page_ref.set_title(title);
                    render_display_detail(&detail_ref, port, &rename_ref);
                }
            });
        }

        {
            let split_ref = split_view.clone();
            list.connect_row_activated(move |_, _| {
                split_ref.set_show_content(true);
            });
        }

        Self {
            widget: split_view,
            content_page,
            list,
            detail_box,
            selected_id,
            snapshot,
        }
    }

    pub fn update(&self, snapshot: Rc<SystemSnapshot>) {
        let prev_selected = self.selected_id.borrow().clone();
        clear_listbox(&self.list);
        *self.snapshot.borrow_mut() = Some(Rc::clone(&snapshot));

        for port in &snapshot.display_ports {
            let row = ListBoxRow::new();
            let hbox = GtkBox::new(Orientation::Horizontal, 8);
            hbox.set_margin_top(8);
            hbox.set_margin_bottom(8);
            hbox.set_margin_start(10);
            hbox.set_margin_end(10);

            let text = GtkBox::new(Orientation::Vertical, 2);
            text.set_hexpand(true);

            let label = port.nickname.as_deref().unwrap_or(&port.connector_name);
            let title_str = if port.connected {
                let mon = port
                    .edid
                    .as_ref()
                    .and_then(|e| e.model_name.clone())
                    .or_else(|| port.edid.as_ref().map(|e| e.manufacturer_name.clone()))
                    .unwrap_or_else(|| "Connected Display".to_string());
                format!("{label} — {mon}")
            } else {
                format!("{label} ({})", port.connector_type)
            };

            let title = Label::new(Some(&title_str));
            title.set_xalign(0.0);
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            if !port.connected {
                title.add_css_class("dim-label");
            }

            let sub_str = if port.connected {
                let mode = port
                    .edid
                    .as_ref()
                    .and_then(|e| e.preferred_mode.as_ref())
                    .map(|m| format!("{}×{} @ {:.0} Hz", m.width, m.height, m.refresh_hz))
                    .or_else(|| port.modes.first().cloned())
                    .unwrap_or_else(|| port.connector_type.clone());
                format!("{} • {mode}", port.card_name)
            } else {
                format!(
                    "{} • {}",
                    port.card_name,
                    port.gpu_name.as_deref().unwrap_or("Unplugged port")
                )
            };

            let sub = Label::new(Some(&sub_str));
            sub.set_xalign(0.0);
            sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            sub.add_css_class("caption");
            sub.add_css_class("dim-label");

            text.append(&title);
            text.append(&sub);
            hbox.append(&text);

            if port.connected {
                hbox.append(&pill_label("Connected", "badge-connected"));
            } else {
                hbox.append(&pill_label("Empty", "badge-empty"));
            }

            row.set_child(Some(&hbox));
            self.list.append(&row);
        }

        if snapshot.display_ports.is_empty() {
            clear_box(&self.detail_box);
            let status = adw::StatusPage::builder()
                .icon_name("video-display-symbolic")
                .title("No DRM Display Connectors Found")
                .description("Could not find display outputs in /sys/class/drm.")
                .build();
            self.detail_box.append(&status);
        } else {
            let select_idx = prev_selected
                .as_deref()
                .and_then(|id| snapshot.display_ports.iter().position(|d| d.id == id))
                .or_else(|| snapshot.display_ports.iter().position(|d| d.connected))
                .unwrap_or(0);
            if let Some(row) = self.list.row_at_index(select_idx as i32) {
                self.list.select_row(Some(&row));
            }
        }
    }

    /// Select a display port by its DRM `id` (e.g. `card2-DP-2`) and open its detail view.
    pub fn select_display(&self, id: &str) {
        let target_idx = self
            .snapshot
            .borrow()
            .as_deref()
            .and_then(|s| s.display_ports.iter().position(|p| p.id == id));
        if let Some(idx) = target_idx
            && let Some(row) = self.list.row_at_index(idx as i32)
        {
            self.list.select_row(Some(&row));
            self.widget.set_show_content(true);
        }
    }
}

fn render_display_detail(
    detail_box: &GtkBox,
    port: &DisplayPort,
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) {
    clear_box(detail_box);

    // Hero card
    let hero = GtkBox::new(Orientation::Vertical, 8);
    hero.add_css_class("card");
    hero.add_css_class("card-padded");

    let label = port.nickname.as_deref().unwrap_or(&port.connector_name);
    let heading = if port.connected {
        let mon = port
            .edid
            .as_ref()
            .map(|e| {
                format!(
                    "{} {}",
                    e.manufacturer_name,
                    e.model_name.as_deref().unwrap_or("Display")
                )
            })
            .unwrap_or_else(|| "Connected Display".to_string());
        format!("{label} — {mon}")
    } else {
        format!("{label} — Unplugged Port")
    };

    let title = Label::new(Some(&heading));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("title-2");

    let mut badge_items = Vec::new();
    if port.connected {
        badge_items.push(pill_label("CONNECTED", "badge-connected"));
    } else {
        badge_items.push(pill_label("EMPTY / UNPLUGGED", "badge-empty"));
    }
    badge_items.push(pill_label(&port.connector_type, "badge-info"));
    if port.enabled {
        badge_items.push(pill_label("Enabled", "speed-5g"));
    }
    if let Some(edid) = &port.edid {
        if edid.cta_hdr_supported {
            badge_items.push(pill_label("HDR", "speed-usb4"));
        }
        if let Some(bpc) = edid.color_bit_depth {
            badge_items.push(pill_label(&format!("{bpc}-bit Color"), "speed-low"));
        }
    }
    let badges = badge_wrap_box(badge_items);

    hero.append(&title);
    hero.append(&badges);
    detail_box.append(&hero);

    // Connector / Port Hardware Details
    let port_grp = adw::PreferencesGroup::builder()
        .title(esc("Port & Output Interface"))
        .build();
    let label_row = kv_row(
        "Port Label",
        port.nickname.as_deref().unwrap_or(&port.connector_name),
    );
    label_row.add_suffix(&rename_port_button(
        format!("display:{}", port.id),
        port.connector_name.clone(),
        port.nickname.clone(),
        Rc::clone(on_rename_port),
    ));
    port_grp.add(&label_row);
    port_grp.add(&kv_row("Connector", &port.connector_name));
    port_grp.add(&kv_row("Connector Type", &port.connector_type));
    port_grp.add(&kv_row("Connection Status", &port.status));
    port_grp.add(&kv_row(
        "Output Enabled",
        if port.enabled { "Yes" } else { "No" },
    ));
    port_grp.add(&kv_row("DPMS Power State", &port.dpms));
    if let Some(gpu) = &port.gpu_name {
        port_grp.add(&kv_row("Owning GPU / Adapter", gpu));
    }
    if let Some(pci) = &port.gpu_pci_address {
        port_grp.add(&kv_row_mono("GPU PCI Address", pci));
    }
    if let Some(cid) = port.connector_id {
        port_grp.add(&kv_row_mono("DRM Connector ID", &cid.to_string()));
    }
    port_grp.add(&kv_row_mono("Sysfs Path", &port.sysfs_path));
    detail_box.append(&port_grp);

    // EDID Details (when connected)
    if let Some(edid) = &port.edid {
        let edid_grp = adw::PreferencesGroup::builder()
            .title(esc("Monitor Identity & EDID"))
            .description(esc(&format!(
                "EDID v{} ({} bytes, {} extension {})",
                edid.edid_version,
                edid.raw_size,
                edid.extension_blocks,
                plural(edid.extension_blocks as usize, "block", "blocks")
            )))
            .build();
        edid_grp.add(&kv_row(
            "Manufacturer",
            &format!("{} ({})", edid.manufacturer_name, edid.manufacturer_pnp),
        ));
        if let Some(m) = &edid.model_name {
            edid_grp.add(&kv_row("Model Name", m));
        }
        if let Some(s) = &edid.serial_number {
            edid_grp.add(&kv_row_mono("Serial Number", s));
        }
        edid_grp.add(&kv_row_mono(
            "Product Code",
            &format!("0x{:04x}", edid.product_code),
        ));
        if let Some(yr) = edid.manufacture_year {
            let date = match edid.manufacture_week {
                Some(wk) => format!("Week {wk}, {yr}"),
                None => format!("{yr}"),
            };
            edid_grp.add(&kv_row("Manufacture Date", &date));
        }
        if let Some(mode) = &edid.preferred_mode {
            edid_grp.add(&kv_row(
                "Native / Preferred Timing",
                &format!(
                    "{} × {} @ {:.2} Hz ({:.2} MHz pixel clock{})",
                    mode.width,
                    mode.height,
                    mode.refresh_hz,
                    mode.pixel_clock_mhz,
                    if mode.interlaced { ", Interlaced" } else { "" }
                ),
            ));
        }
        if let Some(diag) = edid.diagonal_inches {
            let dims = match (edid.width_mm, edid.height_mm) {
                (Some(w), Some(h)) => format!("{diag:.1}\" ({w} × {h} mm)"),
                _ => format!("{diag:.1}\""),
            };
            edid_grp.add(&kv_row("Physical Screen Size", &dims));
        }
        edid_grp.add(&kv_row(
            "Signal Type",
            if edid.digital_input { "Digital" } else { "Analog" },
        ));
        if let Some(iface) = &edid.digital_interface {
            edid_grp.add(&kv_row("EDID Digital Interface", iface));
        }
        if let Some(bpc) = edid.color_bit_depth {
            edid_grp.add(&kv_row("Color Bit Depth", &format!("{bpc} bits per channel")));
        }

        let mut caps = Vec::new();
        if edid.cta_hdr_supported {
            caps.push("HDR Static Metadata");
        }
        if edid.cta_audio_supported {
            caps.push("Digital Audio");
        }
        if edid.cta_ycbcr444 {
            caps.push("YCbCr 4:4:4");
        }
        if edid.cta_ycbcr422 {
            caps.push("YCbCr 4:2:2");
        }
        if !caps.is_empty() {
            edid_grp.add(&kv_row("CTA-861 Capabilities", &caps.join(" • ")));
        }

        detail_box.append(&edid_grp);
    }

    // Supported Modes
    if !port.modes.is_empty() {
        let mode_grp = adw::PreferencesGroup::builder()
            .title("Reported Display Modes")
            .build();
        let exp = adw::ExpanderRow::builder()
            .title(esc(&format!(
                "{} supported {}",
                port.modes.len(),
                plural(port.modes.len(), "resolution", "resolutions")
            )))
            .subtitle(esc(&format!("Top mode: {}", port.modes[0])))
            .build();
        for m in &port.modes {
            let r = adw::ActionRow::builder().title(esc(m)).build();
            r.add_css_class("monospace-value");
            exp.add_row(&r);
        }
        mode_grp.add(&exp);
        detail_box.append(&mode_grp);
    }
}
