use crate::backend::model::{Diagnostic, SystemSnapshot, UsbDevice};
use crate::ui::helpers::{clear_box, clear_listbox};
use crate::ui::usb_detail::{render_usb_detail, usb_item_title};
use crate::ui::usb_rows::{
    build_controller_row, build_device_row, build_empty_hub_port_row, build_empty_phys_port_row,
    build_thunderbolt_row, build_typec_row, device_matches_query, hub_port_matches_query,
    phys_port_matches_query, thunderbolt_matches_query, typec_matches_query,
};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, CheckButton, ListBox, ListBoxRow, MenuButton, Orientation, PolicyType, Popover,
    ScrolledWindow, SearchEntry, SelectionMode,
};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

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

/// Lightweight handle pointing into the shared `Rc<SystemSnapshot>` without cloning
/// controllers, ports, or devices into the sidebar state.
pub enum UsbItemKey {
    TypeC(usize),
    Thunderbolt(usize),
    Controller(usize),
    Device {
        ctrl_idx: usize,
        phys_idx: Option<usize>,
        device: Arc<UsbDevice>,
    },
    EmptyPhysicalPort {
        ctrl_idx: usize,
        phys_idx: usize,
    },
    EmptyHubPort {
        hub: Arc<UsbDevice>,
        port_idx: usize,
    },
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
    items: Rc<RefCell<Vec<UsbItemKey>>>,
    selected_id: Rc<RefCell<Option<String>>>,
    snapshot: Rc<RefCell<Option<Rc<SystemSnapshot>>>>,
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

        let pop_box = GtkBox::new(Orientation::Vertical, 2);
        pop_box.set_margin_top(6);
        pop_box.set_margin_bottom(6);
        pop_box.set_margin_start(6);
        pop_box.set_margin_end(6);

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
            b.add_css_class("filter-option");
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
        let items: Rc<RefCell<Vec<UsbItemKey>>> = Rc::new(RefCell::new(Vec::new()));
        let selected_id: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let snapshot: Rc<RefCell<Option<Rc<SystemSnapshot>>>> = Rc::new(RefCell::new(None));

        {
            let items_ref = Rc::clone(&items);
            let sel_ref = Rc::clone(&selected_id);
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
                let snap_borrow = snap_ref.borrow();
                let Some(snap) = snap_borrow.as_deref() else {
                    return;
                };
                let items_borrow = items_ref.borrow();
                if let Some(item) = items_borrow.get(idx as usize) {
                    *sel_ref.borrow_mut() = usb_item_stable_id(snap, item);
                    content_page_ref.set_title(&usb_item_title(snap, item));
                    render_usb_detail(&detail_ref, snap, item, &rename_ref);
                }
            });
        }

        {
            let split_ref = split_view.clone();
            list.connect_row_activated(move |_, _| {
                split_ref.set_show_content(true);
            });
        }

        let make_rebuild = || {
            let list_c = list.clone();
            let detail_c = detail_box.clone();
            let search_c = search.clone();
            let filter_c = Rc::clone(&filter);
            let items_c = Rc::clone(&items);
            let sel_c = Rc::clone(&selected_id);
            let snap_c = Rc::clone(&snapshot);
            move || {
                if let Some(snap) = snap_c.borrow().as_deref() {
                    rebuild_usb_list(
                        &list_c,
                        &detail_c,
                        snap,
                        &search_c.text(),
                        *filter_c.borrow(),
                        &items_c,
                        &sel_c,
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
            selected_id,
            snapshot,
        }
    }

    pub fn update(&self, snap: Rc<SystemSnapshot>) {
        let search_text = self.search.text();
        let current_filter = *self.filter.borrow();
        // Store the new snapshot before rebuilding so row selection renders it immediately.
        *self.snapshot.borrow_mut() = Some(Rc::clone(&snap));
        rebuild_usb_list(
            &self.list,
            &self.detail_box,
            &snap,
            &search_text,
            current_filter,
            &self.items,
            &self.selected_id,
        );
    }

    fn reset_filter_if(&self, predicate: impl FnOnce(UsbFilter) -> bool) {
        if !self.search.text().is_empty() || predicate(*self.filter.borrow()) {
            self.search.set_text("");
            self.btn_all.set_active(true);
            *self.filter.borrow_mut() = UsbFilter::All;
            self.filter_btn.remove_css_class("filter-active");
            self.filter_btn.set_tooltip_text(Some("Filter: All"));
            if let Some(snap) = self.snapshot.borrow().as_deref() {
                rebuild_usb_list(
                    &self.list,
                    &self.detail_box,
                    snap,
                    "",
                    UsbFilter::All,
                    &self.items,
                    &self.selected_id,
                );
            }
        }
    }

    /// Select a USB device by `sys_name` and open its detail view (works in both expanded & collapsed modes).
    pub fn select_device(&self, sys_name: &str) {
        self.reset_filter_if(|f| {
            matches!(f, UsbFilter::EmptyPorts | UsbFilter::Hubs | UsbFilter::UsbC)
        });
        let target_idx = self.items.borrow().iter().position(|it| match it {
            UsbItemKey::Device { device, .. } => device.sys_name == sys_name,
            _ => false,
        });
        if let Some(idx) = target_idx
            && let Some(row) = self.list.row_at_index(idx as i32)
        {
            self.list.select_row(Some(&row));
            self.widget.set_show_content(true);
        }
    }

    /// Jump straight to the first USB-C port or Thunderbolt controller/router.
    pub fn select_typec_or_tb(&self) {
        self.reset_filter_if(|f| f != UsbFilter::All);
        let target_idx = self
            .items
            .borrow()
            .iter()
            .position(|it| matches!(it, UsbItemKey::TypeC(_) | UsbItemKey::Thunderbolt(_)));
        if let Some(idx) = target_idx
            && let Some(row) = self.list.row_at_index(idx as i32)
        {
            self.list.select_row(Some(&row));
            self.widget.set_show_content(true);
        }
    }
}

fn usb_item_stable_id(snap: &SystemSnapshot, item: &UsbItemKey) -> Option<String> {
    match item {
        UsbItemKey::TypeC(idx) => snap.typec_ports.get(*idx).map(|p| format!("typec:{}", p.name)),
        UsbItemKey::Thunderbolt(idx) => snap
            .thunderbolt_devices
            .get(*idx)
            .map(|tb| format!("tb:{}", tb.sys_name)),
        UsbItemKey::Controller(idx) => snap
            .usb_controllers
            .get(*idx)
            .map(|c| format!("ctrl:{}", c.pci_address)),
        UsbItemKey::Device { device, .. } => Some(format!("dev:{}", device.sys_name)),
        UsbItemKey::EmptyPhysicalPort { ctrl_idx, phys_idx } => snap
            .usb_controllers
            .get(*ctrl_idx)
            .and_then(|c| c.physical_ports.get(*phys_idx))
            .map(|p| format!("phys:{}", p.storage_key)),
        UsbItemKey::EmptyHubPort { hub, port_idx } => hub
            .ports
            .get(*port_idx)
            .map(|p| format!("hubport:{}", p.id)),
    }
}

fn rebuild_usb_list(
    list: &ListBox,
    detail_box: &GtkBox,
    snap: &SystemSnapshot,
    query: &str,
    filter: UsbFilter,
    items_store: &Rc<RefCell<Vec<UsbItemKey>>>,
    selected_id: &Rc<RefCell<Option<String>>>,
) {
    let prev_selected = selected_id.borrow().clone();
    clear_listbox(list);
    let mut new_items = Vec::new();
    let q = query.trim().to_ascii_lowercase();

    if matches!(
        filter,
        UsbFilter::All | UsbFilter::Connected | UsbFilter::EmptyPorts | UsbFilter::UsbC
    ) {
        for (idx, port) in snap.typec_ports.iter().enumerate() {
            let include = match filter {
                UsbFilter::Connected => port.partner.is_some(),
                UsbFilter::EmptyPorts => port.partner.is_none(),
                _ => true,
            };
            if include && typec_matches_query(port, &q) {
                list.append(&build_typec_row(port));
                new_items.push(UsbItemKey::TypeC(idx));
            }
        }
        for (idx, tb) in snap.thunderbolt_devices.iter().enumerate() {
            if filter != UsbFilter::EmptyPorts && thunderbolt_matches_query(tb, &q) {
                list.append(&build_thunderbolt_row(tb));
                new_items.push(UsbItemKey::Thunderbolt(idx));
            }
        }
    }

    if filter != UsbFilter::UsbC {
        for (ctrl_idx, ctrl) in snap.usb_controllers.iter().enumerate() {
            let mut ctrl_rows: Vec<(ListBoxRow, UsbItemKey)> = Vec::new();

            if filter == UsbFilter::Hubs {
                for hub in &ctrl.root_hubs {
                    collect_hub_rows(
                        ctrl_idx,
                        &Arc::new(hub.clone()),
                        0,
                        &q,
                        &snap.diagnostics,
                        &mut ctrl_rows,
                    );
                }
            } else {
                for (phys_idx, phys) in ctrl.physical_ports.iter().enumerate() {
                    if let Some(dev) = &phys.device {
                        if matches!(filter, UsbFilter::All | UsbFilter::Connected)
                            && (device_matches_query(dev, &q) || phys_port_matches_query(phys, &q))
                        {
                            let has_diag =
                                snap.diagnostics.iter().any(|d| d.target_id == dev.sys_name);
                            ctrl_rows.push((
                                build_device_row(dev, Some(phys), 0, has_diag),
                                UsbItemKey::Device {
                                    ctrl_idx,
                                    phys_idx: Some(phys_idx),
                                    device: Arc::clone(dev),
                                },
                            ));
                        }
                        collect_downstream_rows(
                            ctrl_idx,
                            dev,
                            1,
                            &q,
                            filter,
                            &snap.diagnostics,
                            &mut ctrl_rows,
                        );
                    } else if matches!(filter, UsbFilter::All | UsbFilter::EmptyPorts) {
                        if phys.connect_type == "not used" && q.is_empty() {
                            continue;
                        }
                        if phys_port_matches_query(phys, &q) {
                            ctrl_rows.push((
                                build_empty_phys_port_row(phys),
                                UsbItemKey::EmptyPhysicalPort { ctrl_idx, phys_idx },
                            ));
                        }
                    }
                }
            }

            let ctrl_matches = q.is_empty()
                || ctrl.name.to_ascii_lowercase().contains(&q)
                || ctrl.pci_address.to_ascii_lowercase().contains(&q);

            if !ctrl_rows.is_empty() || (ctrl_matches && filter == UsbFilter::All) {
                list.append(&build_controller_row(ctrl, !new_items.is_empty()));
                new_items.push(UsbItemKey::Controller(ctrl_idx));
                for (r, item) in ctrl_rows {
                    list.append(&r);
                    new_items.push(item);
                }
            }
        }
    }

    let select_idx = prev_selected
        .as_deref()
        .and_then(|prev| {
            new_items
                .iter()
                .position(|it| usb_item_stable_id(snap, it).as_deref() == Some(prev))
        })
        .or_else(|| {
            new_items.iter().position(|it| {
                matches!(
                    it,
                    UsbItemKey::Device { .. } | UsbItemKey::TypeC(_) | UsbItemKey::Thunderbolt(_)
                )
            })
        })
        .unwrap_or(0);
    let has_items = !new_items.is_empty();
    *items_store.borrow_mut() = new_items;

    if has_items {
        if let Some(row) = list
            .row_at_index(select_idx as i32)
            .or_else(|| list.row_at_index(0))
        {
            list.select_row(Some(&row));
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
    ctrl_idx: usize,
    parent: &Arc<UsbDevice>,
    depth: usize,
    q: &str,
    filter: UsbFilter,
    diags: &[Diagnostic],
    out: &mut Vec<(ListBoxRow, UsbItemKey)>,
) {
    for (port_idx, port) in parent.ports.iter().enumerate() {
        if let Some(child) = &port.device {
            if matches!(filter, UsbFilter::All | UsbFilter::Connected)
                && device_matches_query(child, q)
            {
                let has_diag = diags.iter().any(|d| d.target_id == child.sys_name);
                out.push((
                    build_device_row(child, None, depth, has_diag),
                    UsbItemKey::Device {
                        ctrl_idx,
                        phys_idx: None,
                        device: Arc::clone(child),
                    },
                ));
            }
            collect_downstream_rows(ctrl_idx, child, depth + 1, q, filter, diags, out);
        } else if matches!(filter, UsbFilter::All | UsbFilter::EmptyPorts) {
            if port.connect_type == "not used" && q.is_empty() {
                continue;
            }
            if hub_port_matches_query(port, q) {
                out.push((
                    build_empty_hub_port_row(port, depth),
                    UsbItemKey::EmptyHubPort {
                        hub: Arc::clone(parent),
                        port_idx,
                    },
                ));
            }
        }
    }
}

fn collect_hub_rows(
    ctrl_idx: usize,
    dev: &Arc<UsbDevice>,
    depth: usize,
    q: &str,
    diags: &[Diagnostic],
    out: &mut Vec<(ListBoxRow, UsbItemKey)>,
) {
    if dev.is_hub && device_matches_query(dev, q) {
        let has_diag = diags.iter().any(|d| d.target_id == dev.sys_name);
        out.push((
            build_device_row(dev, None, depth, has_diag),
            UsbItemKey::Device {
                ctrl_idx,
                phys_idx: None,
                device: Arc::clone(dev),
            },
        ));
    }
    for port in &dev.ports {
        if let Some(child) = &port.device {
            collect_hub_rows(ctrl_idx, child, depth + 1, q, diags, out);
        }
    }
}
