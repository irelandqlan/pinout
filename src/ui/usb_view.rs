use crate::backend::model::{
    Diagnostic, PhysicalUsbPort, SpeedTier, SystemSnapshot, ThunderboltDevice, TypeCPort,
    UsbController, UsbDevice, UsbPort,
};
use crate::ui::helpers::{
    badge_wrap_box, clear_box, clear_listbox, esc, format_duration_ms, info_button, kv_row,
    kv_row_mono, pill_label, rename_port_button, severity_badge, speed_badge,
};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, CheckButton, Image, Label, ListBox, ListBoxRow, MenuButton, Orientation,
    PolicyType, Popover, ScrolledWindow, SearchEntry, SelectionMode,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum UsbFilter {
    All,
    Connected,
    EmptyPorts,
    Hubs,
    UsbC,
}

impl UsbFilter {
    fn label(self) -> &'static str {
        match self {
            UsbFilter::All => "All",
            UsbFilter::Connected => "Connected",
            UsbFilter::EmptyPorts => "Empty Ports",
            UsbFilter::Hubs => "Hubs",
            UsbFilter::UsbC => "USB-C & TB",
        }
    }
}

#[derive(Clone)]
enum UsbItem {
    TypeC(TypeCPort),
    Thunderbolt(ThunderboltDevice),
    Controller(UsbController),
    Device {
        device: UsbDevice,
        physical_port: Option<PhysicalUsbPort>,
    },
    EmptyPhysicalPort(PhysicalUsbPort),
    EmptyHubPort(UsbPort),
}

pub struct UsbView {
    pub widget: adw::NavigationSplitView,
    pub content_page: adw::NavigationPage,
    list: ListBox,
    detail_box: GtkBox,
    search: SearchEntry,
    filter_btn: MenuButton,
    btn_all: CheckButton,
    filter: Rc<RefCell<UsbFilter>>,
    items: Rc<RefCell<Vec<UsbItem>>>,
    snapshot: Rc<RefCell<Option<SystemSnapshot>>>,
}

impl UsbView {
    pub fn new(on_rename_port: impl Fn(String, Option<String>) + 'static) -> Self {
        let on_rename_port: Rc<dyn Fn(String, Option<String>)> = Rc::new(on_rename_port);
        let split_view = adw::NavigationSplitView::builder()
            .min_sidebar_width(260.0)
            .max_sidebar_width(380.0)
            .sidebar_width_fraction(0.34)
            .build();
        split_view.add_css_class("flat-split");

        // Left sidebar: flush GNOME HIG layout (controls padded, .navigation-sidebar flush)
        let sidebar = GtkBox::new(Orientation::Vertical, 0);

        let controls = GtkBox::new(Orientation::Horizontal, 0);
        controls.add_css_class("linked");
        controls.set_margin_top(10);
        controls.set_margin_bottom(6);
        controls.set_margin_start(12);
        controls.set_margin_end(12);

        let search = SearchEntry::builder()
            .placeholder_text("Search devices, ports…")
            .hexpand(true)
            .build();
        controls.append(&search);

        // GNOME-style Filter popover button beside the search bar
        let pop_box = GtkBox::new(Orientation::Vertical, 4);
        pop_box.set_margin_top(6);
        pop_box.set_margin_bottom(6);
        pop_box.set_margin_start(8);
        pop_box.set_margin_end(8);

        let btn_all = CheckButton::builder()
            .label("All Ports & Devices")
            .active(true)
            .build();
        let btn_conn = CheckButton::builder()
            .label("Connected Only")
            .group(&btn_all)
            .build();
        let btn_empty = CheckButton::builder()
            .label("Empty Ports")
            .group(&btn_all)
            .build();
        let btn_hubs = CheckButton::builder()
            .label("Hubs")
            .group(&btn_all)
            .build();
        let btn_usbc = CheckButton::builder()
            .label("USB-C & Thunderbolt")
            .group(&btn_all)
            .build();
        for b in [&btn_all, &btn_conn, &btn_empty, &btn_hubs, &btn_usbc] {
            pop_box.append(b);
        }

        let popover = Popover::builder().child(&pop_box).build();
        let filter_btn = MenuButton::builder()
            .icon_name("filter-symbolic")
            .popover(&popover)
            .tooltip_text("Filter: All")
            .build();
        controls.append(&filter_btn);
        sidebar.append(&controls);

        let list = ListBox::builder()
            .selection_mode(SelectionMode::Single)
            .activate_on_single_click(true)
            .build();
        list.add_css_class("navigation-sidebar");

        let list_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        sidebar.append(&list_scroll);

        let sidebar_page = adw::NavigationPage::builder()
            .title("USB Ports")
            .child(&sidebar)
            .build();

        // Right detail pane (no inner headerbar — the main window HeaderBar hosts Back + Title!)
        let detail_box = GtkBox::new(Orientation::Vertical, 18);
        detail_box.set_margin_top(16);
        detail_box.set_margin_bottom(24);
        detail_box.set_margin_start(16);
        detail_box.set_margin_end(16);
        detail_box.set_vexpand(true);

        let detail_clamp = adw::Clamp::builder()
            .maximum_size(900)
            .tightening_threshold(520)
            .vexpand(true)
            .child(&detail_box)
            .build();
        let detail_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .hexpand(true)
            .vexpand(true)
            .child(&detail_clamp)
            .build();

        let content_page = adw::NavigationPage::builder()
            .title("Details")
            .child(&detail_scroll)
            .build();

        split_view.set_sidebar(Some(&sidebar_page));
        split_view.set_content(Some(&content_page));

        let filter = Rc::new(RefCell::new(UsbFilter::All));
        let items: Rc<RefCell<Vec<UsbItem>>> = Rc::new(RefCell::new(Vec::new()));
        let snapshot: Rc<RefCell<Option<SystemSnapshot>>> = Rc::new(RefCell::new(None));

        // Wire row selection -> detail rendering
        {
            let items_ref = Rc::clone(&items);
            let snap_ref = Rc::clone(&snapshot);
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
                let items_borrow = items_ref.borrow();
                if let Some(item) = items_borrow.get(idx as usize) {
                    let diags = snap_ref
                        .borrow()
                        .as_ref()
                        .map(|s| s.diagnostics.clone())
                        .unwrap_or_default();
                    content_page_ref.set_title(&usb_item_title(item));
                    render_usb_detail(&detail_ref, item, &diags, &rename_ref);
                }
            });
        }

        // Single-clicking a row in collapsed mode pushes to the detail page (GNOME Settings style)
        {
            let split_ref = split_view.clone();
            list.connect_row_activated(move |_, _| {
                split_ref.set_show_content(true);
            });
        }

        // Helper closure to rebuild list on search or filter change
        let make_rebuild = || {
            let list_c = list.clone();
            let detail_c = detail_box.clone();
            let search_c = search.clone();
            let filter_c = Rc::clone(&filter);
            let items_c = Rc::clone(&items);
            let snap_c = Rc::clone(&snapshot);
            move || {
                if let Some(snap) = snap_c.borrow().as_ref() {
                    rebuild_usb_list(
                        &list_c,
                        &detail_c,
                        snap,
                        &search_c.text(),
                        *filter_c.borrow(),
                        &items_c,
                    );
                }
            }
        };

        {
            let rebuild = make_rebuild();
            search.connect_search_changed(move |_| rebuild());
        }

        for (btn, mode) in [
            (&btn_all, UsbFilter::All),
            (&btn_conn, UsbFilter::Connected),
            (&btn_empty, UsbFilter::EmptyPorts),
            (&btn_hubs, UsbFilter::Hubs),
            (&btn_usbc, UsbFilter::UsbC),
        ] {
            let filter_c = Rc::clone(&filter);
            let rebuild = make_rebuild();
            let fbtn_c = filter_btn.clone();
            let pop_c = popover.clone();
            btn.connect_toggled(move |b| {
                if b.is_active() {
                    *filter_c.borrow_mut() = mode;
                    if mode == UsbFilter::All {
                        fbtn_c.remove_css_class("filter-active");
                    } else {
                        fbtn_c.add_css_class("filter-active");
                    }
                    fbtn_c.set_tooltip_text(Some(&format!("Filter: {}", mode.label())));
                    pop_c.popdown();
                    rebuild();
                }
            });
        }

        Self {
            widget: split_view,
            list,
            detail_box,
            content_page,
            search,
            filter_btn,
            btn_all,
            filter,
            items,
            snapshot,
        }
    }

    pub fn update(&self, snap: &SystemSnapshot) {
        let _ = &self.content_page;
        *self.snapshot.borrow_mut() = Some(snap.clone());
        rebuild_usb_list(
            &self.list,
            &self.detail_box,
            snap,
            &self.search.text(),
            *self.filter.borrow(),
            &self.items,
        );
    }

    /// Select a USB device by `sys_name` and open its detail view (works in both expanded & collapsed modes).
    pub fn select_device(&self, sys_name: &str) {
        // Ensure the item isn't hidden by search or a non-matching filter
        let needs_rebuild = !self.search.text().is_empty()
            || matches!(
                *self.filter.borrow(),
                UsbFilter::EmptyPorts | UsbFilter::Hubs | UsbFilter::UsbC
            );
        if needs_rebuild {
            self.search.set_text("");
            self.btn_all.set_active(true);
            *self.filter.borrow_mut() = UsbFilter::All;
            self.filter_btn.remove_css_class("filter-active");
            self.filter_btn.set_tooltip_text(Some("Filter: All"));
            if let Some(snap) = self.snapshot.borrow().as_ref() {
                rebuild_usb_list(
                    &self.list,
                    &self.detail_box,
                    snap,
                    "",
                    UsbFilter::All,
                    &self.items,
                );
            }
        }

        let target_idx = self.items.borrow().iter().position(|it| match it {
            UsbItem::Device { device, .. } => device.sys_name == sys_name,
            _ => false,
        });
        if let Some(idx) = target_idx {
            if let Some(row) = self.list.row_at_index(idx as i32) {
                self.list.select_row(Some(&row));
                self.widget.set_show_content(true);
            }
        }
    }

    /// Jump straight to the first USB-C port or Thunderbolt controller/router.
    pub fn select_typec_or_tb(&self) {
        if !self.search.text().is_empty() || *self.filter.borrow() != UsbFilter::All {
            self.search.set_text("");
            self.btn_all.set_active(true);
            *self.filter.borrow_mut() = UsbFilter::All;
            self.filter_btn.remove_css_class("filter-active");
            self.filter_btn.set_tooltip_text(Some("Filter: All"));
            if let Some(snap) = self.snapshot.borrow().as_ref() {
                rebuild_usb_list(
                    &self.list,
                    &self.detail_box,
                    snap,
                    "",
                    UsbFilter::All,
                    &self.items,
                );
            }
        }

        let target_idx = self
            .items
            .borrow()
            .iter()
            .position(|it| matches!(it, UsbItem::TypeC(_) | UsbItem::Thunderbolt(_)));
        if let Some(idx) = target_idx {
            if let Some(row) = self.list.row_at_index(idx as i32) {
                self.list.select_row(Some(&row));
                self.widget.set_show_content(true);
            }
        }
    }
}

fn usb_item_title(item: &UsbItem) -> String {
    match item {
        UsbItem::TypeC(p) => format!("USB-C {}", p.name),
        UsbItem::Thunderbolt(tb) => tb
            .device_name
            .clone()
            .unwrap_or_else(|| tb.sys_name.clone()),
        UsbItem::Controller(c) => c.controller_type.clone(),
        UsbItem::Device { device, .. } => device.display_name(),
        UsbItem::EmptyPhysicalPort(p) => p.display_label.clone(),
        UsbItem::EmptyHubPort(p) => format!("Hub Port {}", p.port_number),
    }
}

fn rebuild_usb_list(
    list: &ListBox,
    detail_box: &GtkBox,
    snap: &SystemSnapshot,
    query: &str,
    filter: UsbFilter,
    items_store: &Rc<RefCell<Vec<UsbItem>>>,
) {
    clear_listbox(list);
    let mut new_items = Vec::new();
    let q = query.trim().to_ascii_lowercase();

    // 1. USB-C PD & Thunderbolt section (shown automatically on hardware that exposes them)
    if matches!(
        filter,
        UsbFilter::All | UsbFilter::Connected | UsbFilter::EmptyPorts | UsbFilter::UsbC
    ) {
        for port in &snap.typec_ports {
            let include = match filter {
                UsbFilter::Connected => port.partner.is_some(),
                UsbFilter::EmptyPorts => port.partner.is_none(),
                _ => true,
            };
            let matches_q = q.is_empty()
                || port.name.to_ascii_lowercase().contains(&q)
                || "usb-c".contains(&q)
                || "typec".contains(&q)
                || port
                    .power_operation_mode
                    .as_deref()
                    .map(|m| m.to_ascii_lowercase().contains(&q))
                    .unwrap_or(false);
            if include && matches_q {
                list.append(&build_typec_row(port));
                new_items.push(UsbItem::TypeC(port.clone()));
            }
        }
        for tb in &snap.thunderbolt_devices {
            let include = filter != UsbFilter::EmptyPorts;
            let matches_q = q.is_empty()
                || tb.sys_name.to_ascii_lowercase().contains(&q)
                || "thunderbolt".contains(&q)
                || "usb4".contains(&q)
                || tb
                    .device_name
                    .as_deref()
                    .map(|n| n.to_ascii_lowercase().contains(&q))
                    .unwrap_or(false)
                || tb
                    .vendor_name
                    .as_deref()
                    .map(|n| n.to_ascii_lowercase().contains(&q))
                    .unwrap_or(false);
            if include && matches_q {
                list.append(&build_thunderbolt_row(tb));
                new_items.push(UsbItem::Thunderbolt(tb.clone()));
            }
        }
    }

    // 2. USB Host Controllers & Physical Ports
    if filter != UsbFilter::UsbC {
        for ctrl in &snap.usb_controllers {
            let mut ctrl_rows: Vec<(ListBoxRow, UsbItem)> = Vec::new();

            if filter == UsbFilter::Hubs {
                // In Hubs filter, show root hubs and external hubs
                for hub in &ctrl.root_hubs {
                    collect_hub_rows(hub, 0, &q, &snap.diagnostics, &mut ctrl_rows);
                }
            } else {
                // Physical-port-first organization (deduplicates USB 2.0 / USB 3.x peer ports!)
                for phys in &ctrl.physical_ports {
                    if let Some(dev) = &phys.device {
                        if matches!(filter, UsbFilter::All | UsbFilter::Connected) {
                            if device_matches_query(dev, &q) || phys_port_matches_query(phys, &q) {
                                let has_diag =
                                    snap.diagnostics.iter().any(|d| d.target_id == dev.sys_name);
                                ctrl_rows.push((
                                    build_device_row(dev, Some(phys), 0, has_diag),
                                    UsbItem::Device {
                                        device: (**dev).clone(),
                                        physical_port: Some(phys.clone()),
                                    },
                                ));
                            }
                        }
                        // Recurse into external hub downstream ports
                        collect_downstream_rows(
                            dev,
                            1,
                            &q,
                            filter,
                            &snap.diagnostics,
                            &mut ctrl_rows,
                        );
                    } else if matches!(filter, UsbFilter::All | UsbFilter::EmptyPorts) {
                        // Hide firmware-marked "not used" pins unless explicitly searching
                        if phys.connect_type == "not used" && q.is_empty() {
                            continue;
                        }
                        if phys_port_matches_query(phys, &q) {
                            ctrl_rows.push((
                                build_empty_phys_port_row(phys),
                                UsbItem::EmptyPhysicalPort(phys.clone()),
                            ));
                        }
                    }
                }
            }

            let ctrl_matches = q.is_empty()
                || ctrl.name.to_ascii_lowercase().contains(&q)
                || ctrl.pci_address.to_ascii_lowercase().contains(&q);

            if !ctrl_rows.is_empty() || (ctrl_matches && filter == UsbFilter::All) {
                let row = build_controller_row(ctrl);
                list.append(&row);
                new_items.push(UsbItem::Controller(ctrl.clone()));
                for (r, item) in ctrl_rows {
                    list.append(&r);
                    new_items.push(item);
                }
            }
        }
    }

    *items_store.borrow_mut() = new_items;

    if let Some(first) = list.row_at_index(0) {
        let select_idx = items_store
            .borrow()
            .iter()
            .position(|it| {
                matches!(
                    it,
                    UsbItem::Device { .. } | UsbItem::TypeC(_) | UsbItem::Thunderbolt(_)
                )
            })
            .unwrap_or(0);
        if let Some(row) = list.row_at_index(select_idx as i32) {
            list.select_row(Some(&row));
        } else {
            list.select_row(Some(&first));
        }
    } else {
        clear_box(detail_box);
        let status = adw::StatusPage::builder()
            .icon_name("system-search-symbolic")
            .title("No matching USB devices or ports")
            .description("Try clearing your search or changing the filter.")
            .vexpand(true)
            .valign(gtk4::Align::Center)
            .build();
        detail_box.append(&status);
    }
}

fn collect_downstream_rows(
    parent: &UsbDevice,
    depth: usize,
    q: &str,
    filter: UsbFilter,
    diags: &[Diagnostic],
    out: &mut Vec<(ListBoxRow, UsbItem)>,
) {
    for port in &parent.ports {
        if let Some(child) = &port.device {
            if matches!(filter, UsbFilter::All | UsbFilter::Connected)
                && device_matches_query(child, q)
            {
                let has_diag = diags.iter().any(|d| d.target_id == child.sys_name);
                out.push((
                    build_device_row(child, None, depth, has_diag),
                    UsbItem::Device {
                        device: (**child).clone(),
                        physical_port: None,
                    },
                ));
            }
            collect_downstream_rows(child, depth + 1, q, filter, diags, out);
        } else if matches!(filter, UsbFilter::All | UsbFilter::EmptyPorts) {
            if port.connect_type == "not used" && q.is_empty() {
                continue;
            }
            if hub_port_matches_query(port, q) {
                out.push((
                    build_empty_hub_port_row(port, depth),
                    UsbItem::EmptyHubPort(port.clone()),
                ));
            }
        }
    }
}

fn collect_hub_rows(
    dev: &UsbDevice,
    depth: usize,
    q: &str,
    diags: &[Diagnostic],
    out: &mut Vec<(ListBoxRow, UsbItem)>,
) {
    if dev.is_hub && device_matches_query(dev, q) {
        let has_diag = diags.iter().any(|d| d.target_id == dev.sys_name);
        out.push((
            build_device_row(dev, None, depth, has_diag),
            UsbItem::Device {
                device: dev.clone(),
                physical_port: None,
            },
        ));
    }
    for port in &dev.ports {
        if let Some(child) = &port.device {
            collect_hub_rows(child, depth + 1, q, diags, out);
        }
    }
}

fn device_matches_query(dev: &UsbDevice, q: &str) -> bool {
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
            .map(|s| s.to_ascii_lowercase().contains(q))
            .unwrap_or(false)
        || dev.interfaces.iter().any(|i| {
            i.driver
                .as_deref()
                .map(|d| d.to_ascii_lowercase().contains(q))
                .unwrap_or(false)
                || i.class_name.to_ascii_lowercase().contains(q)
        })
}

fn phys_port_matches_query(port: &PhysicalUsbPort, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    port.id.to_ascii_lowercase().contains(q)
        || port.display_label.to_ascii_lowercase().contains(q)
        || port.connect_type.to_ascii_lowercase().contains(q)
        || port
            .usb2_port_id
            .as_deref()
            .map(|s| s.to_ascii_lowercase().contains(q))
            .unwrap_or(false)
        || port
            .usb3_port_id
            .as_deref()
            .map(|s| s.to_ascii_lowercase().contains(q))
            .unwrap_or(false)
}

fn hub_port_matches_query(port: &UsbPort, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    port.id.to_ascii_lowercase().contains(q)
        || port.connect_type.to_ascii_lowercase().contains(q)
}

fn build_controller_row(ctrl: &UsbController) -> ListBoxRow {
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

fn build_device_row(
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
        format!("{} • {}:{}{power_str}", dev.sys_name, dev.vendor_id, dev.product_id)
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

fn build_empty_phys_port_row(port: &PhysicalUsbPort) -> ListBoxRow {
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

fn build_empty_hub_port_row(port: &UsbPort, depth: usize) -> ListBoxRow {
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

fn build_typec_row(port: &TypeCPort) -> ListBoxRow {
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

fn build_thunderbolt_row(tb: &ThunderboltDevice) -> ListBoxRow {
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

fn render_usb_detail(
    detail_box: &GtkBox,
    item: &UsbItem,
    diags: &[Diagnostic],
    on_rename_port: &Rc<dyn Fn(String, Option<String>)>,
) {
    clear_box(detail_box);
    match item {
        UsbItem::TypeC(port) => render_typec_detail(detail_box, port),
        UsbItem::Thunderbolt(tb) => render_thunderbolt_detail(detail_box, tb),
        UsbItem::Controller(ctrl) => render_controller_detail(detail_box, ctrl),
        UsbItem::Device {
            device,
            physical_port,
        } => render_device_detail(detail_box, device, physical_port.as_ref(), diags, on_rename_port),
        UsbItem::EmptyPhysicalPort(port) => {
            render_empty_phys_port_detail(detail_box, port, diags, on_rename_port)
        }
        UsbItem::EmptyHubPort(port) => render_empty_hub_port_detail(detail_box, port, diags),
    }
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
            .title(&esc(&format!("Live Power Telemetry ({})", ps.name)))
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
            c_grp.add(&kv_row(
                "EPR 240W Capable",
                if epr { "Yes" } else { "No" },
            ));
        }
        if let Some(vdo) = &cable.product_type_vdo1 {
            c_grp.add(&kv_row_mono("Product Type VDO1", vdo));
        }
        detail_box.append(&c_grp);
    }

    if let Some(partner) = &port.partner {
        let p_grp = adw::PreferencesGroup::builder()
            .title("Connected Partner")
            .description(&esc(&format!(
                "USB PD: {} • {} Source PDO(s) • {} Alt Mode(s)",
                if partner.supports_usb_power_delivery {
                    "Yes"
                } else {
                    "No"
                },
                partner.pd_source_pdos.len(),
                partner.alt_modes.len()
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
        grp.add(&kv_row("RX Link", &format!("{rx} × {lanes} lane(s)")));
    }
    if let (Some(tx), Some(lanes)) = (&tb.tx_speed, tb.tx_lanes) {
        grp.add(&kv_row("TX Link", &format!("{tx} × {lanes} lane(s)")));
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
    let badges = badge_wrap_box(badge_items);

    hero.append(&title);
    hero.append(&badges);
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
        &format!("{} root hub(s)", ctrl.root_hubs.len()),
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
    // 1. Native GNOME HIG Hero Card (no custom outline)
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
        badge_items.push(pill_label(
            &format!("{ma} mA ({watts:.2}W)"),
            "badge-info",
        ));
    }
    if dev.self_powered {
        badge_items.push(pill_label("Self-Powered", "badge-connected"));
    } else {
        badge_items.push(pill_label("Bus-Powered", "speed-low"));
    }
    let badges = badge_wrap_box(badge_items);

    hero.append(&title);
    hero.append(&sub);
    hero.append(&badges);
    detail_box.append(&hero);

    // 2. Diagnostics (top priority if any warnings/issues exist)
    let dev_diags: Vec<_> = diags.iter().filter(|d| d.target_id == dev.sys_name).collect();
    if !dev_diags.is_empty() {
        let dgrp = adw::PreferencesGroup::builder()
            .title("Diagnostics")
            .build();
        for d in dev_diags {
            let row = adw::ActionRow::builder()
                .title(&esc(&d.title))
                .subtitle(&esc(&format!("{} — {}", d.detail, d.recommendation)))
                .build();
            row.add_suffix(&severity_badge(d.severity));
            dgrp.add(&row);
        }
        detail_box.append(&dgrp);
    }

    // 3. Connection, Speed & Power (most important user-facing info FIRST!)
    let conn_grp = adw::PreferencesGroup::builder()
        .title(&esc("Connection, Speed & Power"))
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

        let ctrl_max_row = kv_row("Controller Max Speed", &p.max_speed_label);
        ctrl_max_row.add_suffix(&info_button(
            "Controller Max Speed",
            "Linux reports the maximum speed of the underlying USB host controller, not individual motherboard PCB trace or retimer limits. On many motherboards, some ports wired to a 10 Gbps controller are electrically capped at 5 Gbps (USB 3.2 Gen 1). Plug in a 10 Gbps device to verify a port's real speed.",
        ));
        conn_grp.add(&ctrl_max_row);

        let verified_str = match p.verified_max_speed_mbps {
            Some(v) => SpeedTier::from_mbps(Some(v), None).1,
            None => "Not yet verified".to_string(),
        };
        let verified_row = kv_row("Verified Port Speed", &verified_str);
        verified_row.add_suffix(&info_button(
            "Verified Port Speed",
            "Pinout automatically remembers the highest negotiated link speed ever observed on each physical port (saved in ~/.local/share/pinout/ports.json) so you can tell verified 10 Gbps ports apart from 5 Gbps-capped ports.",
        ));
        conn_grp.add(&verified_row);

        let spec_power = if p.max_speed_mbps.unwrap_or(0) >= 5000 {
            "4.5 W (5V @ 900 mA, USB 3.x spec)"
        } else {
            "2.5 W (5V @ 500 mA, USB 2.0 spec)"
        };
        let spec_pwr_row = kv_row("USB Spec Power Output", spec_power);
        spec_pwr_row.add_suffix(&info_button(
            "USB Spec Power Output",
            "Standard PC USB ports provide up to 2.5 W (USB 2.0) or 4.5 W (USB 3.x) per the USB specification, which is why phones charge slowly from a desktop. Some motherboard USB-C or BC 1.2 ports supply 7.5 W–15 W via hardware resistor signaling, but Linux cannot detect that unless a USB-C Power Delivery controller is exposed under /sys/class/typec.",
        ));
        conn_grp.add(&spec_pwr_row);

        let logical_pair = match (&p.usb3_port_id, &p.usb2_port_id) {
            (Some(u3), Some(u2)) => format!("{u3} (USB 3.x) / {u2} (USB 2.0)"),
            (Some(u3), None) => u3.clone(),
            (None, Some(u2)) => u2.clone(),
            (None, None) => p.id.clone(),
        };
        let logical_row = kv_row_mono("Logical Port(s)", &logical_pair);
        logical_row.add_suffix(&info_button(
            "Paired Logical Ports",
            "A physical USB 3.x socket carries separate USB 2.0 and USB 3.x wires, so Linux exposes two logical root-hub ports linked as peers. Pinout merges them into a single physical port.",
        ));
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

    // 4. Identity & Hardware
    let id_grp = adw::PreferencesGroup::builder()
        .title(&esc("Identity & Hardware"))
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

    // 5. Interfaces & Device Nodes
    if !dev.interfaces.is_empty() {
        let if_grp = adw::PreferencesGroup::builder()
            .title(&esc(&format!("Interfaces & Endpoints ({})", dev.interfaces.len())))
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
                .title(&esc(&title))
                .subtitle(&esc(&format!(
                    "{} • Driver: {drv} • {} endpoint(s)",
                    iface.sys_name,
                    iface.endpoints.len()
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

    // 6. Runtime Power Management & Link Telemetry
    let pm_grp = adw::PreferencesGroup::builder()
        .title(&esc("Runtime Power Management & Telemetry"))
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

    // 7. Hub Downstream Ports Summary
    if !dev.ports.is_empty() {
        let occupied = dev.ports.iter().filter(|p| p.device.is_some()).count();
        let empty = dev.ports.len() - occupied;
        let port_grp = adw::PreferencesGroup::builder()
            .title(&esc(&format!(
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
                .title(&esc(&title))
                .subtitle(&esc(&sub))
                .build();
            r.add_suffix(&badge);
            port_grp.add(&r);
        }
        detail_box.append(&port_grp);
    }

    // 8. Low-Level Inspection (collapsed by default)
    let raw_grp = adw::PreferencesGroup::builder()
        .title("Low-Level Inspection")
        .build();

    if !dev.descriptor_summary.is_empty() {
        let desc_exp = adw::ExpanderRow::builder()
            .title(&esc(&format!(
                "Parsed USB Descriptors ({} bytes)",
                dev.descriptor_bytes_len
            )))
            .subtitle("Decoded from binary sysfs descriptors")
            .build();
        for line in &dev.descriptor_summary {
            let r = adw::ActionRow::builder().title(&esc(line)).build();
            r.add_css_class("monospace-value");
            desc_exp.add_row(&r);
        }
        raw_grp.add(&desc_exp);
    }

    let sysfs_exp = adw::ExpanderRow::builder()
        .title(&esc(&format!("Raw Sysfs Attributes ({})", dev.raw_sysfs.len())))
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
    let badges = badge_wrap_box(badge_items);

    hero.append(&title);
    hero.append(&badges);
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
                .title(&esc(&d.title))
                .subtitle(&esc(&d.detail))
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

    let ctrl_max_row = kv_row("Controller Max Speed", &port.max_speed_label);
    ctrl_max_row.add_suffix(&info_button(
        "Controller Max Speed",
        "Linux reports the maximum speed of the underlying USB host controller, not individual motherboard PCB trace or retimer limits. On many motherboards, some ports wired to a 10 Gbps controller are electrically capped at 5 Gbps (USB 3.2 Gen 1). Plug in a 10 Gbps device to verify a port's real speed.",
    ));
    grp.add(&ctrl_max_row);

    let verified_str = match port.verified_max_speed_mbps {
        Some(v) => SpeedTier::from_mbps(Some(v), None).1,
        None => "Unverified (plug in a device to test)".to_string(),
    };
    let verified_row = kv_row("Verified Port Speed", &verified_str);
    verified_row.add_suffix(&info_button(
        "Verified Port Speed",
        "Pinout automatically remembers the highest negotiated link speed ever observed on each physical port (saved in ~/.local/share/pinout/ports.json) so you can tell verified 10 Gbps ports apart from 5 Gbps-capped ports.",
    ));
    grp.add(&verified_row);

    let spec_power = if port.max_speed_mbps.unwrap_or(0) >= 5000 {
        "4.5 W (5V @ 900 mA, USB 3.x spec)"
    } else {
        "2.5 W (5V @ 500 mA, USB 2.0 spec)"
    };
    let spec_pwr_row = kv_row("USB Spec Power Output", spec_power);
    spec_pwr_row.add_suffix(&info_button(
        "USB Spec Power Output",
        "Standard PC USB ports provide up to 2.5 W (USB 2.0) or 4.5 W (USB 3.x) per the USB specification, which is why phones charge slowly from a desktop. Some motherboard USB-C or BC 1.2 ports supply 7.5 W–15 W via hardware resistor signaling, but Linux cannot detect that unless a USB-C Power Delivery controller is exposed under /sys/class/typec.",
    ));
    grp.add(&spec_pwr_row);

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
        u3_row.add_suffix(&info_button(
            "Paired Logical Ports",
            "A physical USB 3.x socket carries separate USB 2.0 and USB 3.x wires, so Linux exposes two logical root-hub ports linked as peers. Pinout merges them into a single physical port.",
        ));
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
                .title(&esc(&d.title))
                .subtitle(&esc(&d.detail))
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
