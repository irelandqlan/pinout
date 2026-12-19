use crate::backend::demo;
use crate::backend::export::{snapshot_to_json, snapshot_to_markdown};
use crate::backend::model::SystemSnapshot;
use crate::backend::monitor::{ScanMask, diff_snapshots, drain_relevant_uevents, open_uevent_socket};
use crate::backend::{rescan_snapshot, scan_system_with_store};
use crate::backend::store::PortStore;
use crate::ui::display_view::DisplayView;
use crate::ui::events_view::EventsView;
use crate::ui::helpers::esc;
use crate::ui::overview::OverviewView;
use crate::ui::ports_view::PortsView;
use crate::ui::usb_view::UsbView;
use gtk4::prelude::*;
use gtk4::{gio, glib, Button, CssProvider, FileDialog, MenuButton};
use libadwaita as adw;
use libadwaita::prelude::{AdwApplicationWindowExt, AdwDialogExt, NavigationPageExt};
use std::cell::{Cell, RefCell};
use std::fs;
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::time::Duration;

type RefreshHook = Rc<RefCell<Option<Rc<dyn Fn(ScanMask, bool)>>>>;

const BUNDLED_ICONS: &[(&str, &str, &[u8])] = &[
    (
        "filter-symbolic",
        "filter-symbolic.svg",
        include_bytes!("../../data/icons/filter-symbolic.svg"),
    ),
    (
        "usb-disk-symbolic",
        "usb-disk-symbolic.svg",
        include_bytes!("../../data/icons/usb-disk-symbolic.svg"),
    ),
    (
        "stereo-jack-symbolic",
        "stereo-jack-symbolic.svg",
        include_bytes!("../../data/icons/stereo-jack-symbolic.svg"),
    ),
    (
        "thunderbolt-symbolic",
        "thunderbolt-symbolic.svg",
        include_bytes!("../../data/icons/thunderbolt-symbolic.svg"),
    ),
];

pub fn load_css() {
    let provider = CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let theme = gtk4::IconTheme::for_display(&display);
        // Only write fallback SVGs when running outside an installed/Flatpak prefix.
        let missing_any = BUNDLED_ICONS.iter().any(|(icon, _, _)| !theme.has_icon(icon));
        if missing_any {
            let base_dir = glib::user_runtime_dir().join("pinout-icons");
            let icons_dir = base_dir
                .join("hicolor")
                .join("scalable")
                .join("actions");
            if fs::create_dir_all(&icons_dir).is_ok() {
                for (_, filename, bytes) in BUNDLED_ICONS {
                    let target = icons_dir.join(filename);
                    if fs::read(&target).ok().as_deref() != Some(*bytes) {
                        let _ = fs::write(&target, bytes);
                    }
                }
                theme.add_search_path(base_dir);
            }
        }
    }
}

pub fn build_window(app: &adw::Application, demo_mode: bool) -> adw::ApplicationWindow {
    let stack = adw::ViewStack::new();
    let refresh_hook: RefreshHook = Rc::new(RefCell::new(None));
    let port_store = Rc::new(RefCell::new(if demo_mode {
        PortStore::default()
    } else {
        PortStore::load()
    }));

    let on_rename: Rc<dyn Fn(String, Option<String>)> = {
        let hook_c = Rc::clone(&refresh_hook);
        let store_c = Rc::clone(&port_store);
        Rc::new(move |storage_key: String, nickname: Option<String>| {
            if !demo_mode {
                store_c.borrow_mut().set_nickname(&storage_key, nickname);
            }
            let mask = if storage_key.starts_with("display:") {
                ScanMask::DISPLAY
            } else if storage_key.starts_with("net:") || storage_key.starts_with("sata:") {
                ScanMask::PORTS
            } else {
                ScanMask::USB
            };
            if let Some(cb) = hook_c.borrow().as_ref() {
                cb(mask, false);
            }
        })
    };

    let usb_view = {
        let r = Rc::clone(&on_rename);
        Rc::new(UsbView::new(move |k, n| r(k, n)))
    };
    let display_view = {
        let r = Rc::clone(&on_rename);
        Rc::new(DisplayView::new(move |k, n| r(k, n)))
    };
    let ports_view = {
        let r = Rc::clone(&on_rename);
        Rc::new(PortsView::new(move |k, n| r(k, n)))
    };
    let events_view = Rc::new(EventsView::new());

    let overview = {
        let stack_usb = stack.clone();
        let usb_c = Rc::clone(&usb_view);
        let stack_tc = stack.clone();
        let usb_tc = Rc::clone(&usb_view);
        let stack_disp = stack.clone();
        let disp_c = Rc::clone(&display_view);
        let stack_ports = stack.clone();
        Rc::new(OverviewView::new(
            move |sys_name| {
                stack_usb.set_visible_child_name("usb");
                usb_c.select_device(&sys_name);
            },
            move || {
                stack_tc.set_visible_child_name("usb");
                usb_tc.select_typec_or_tb();
            },
            move |disp_id| {
                stack_disp.set_visible_child_name("displays");
                disp_c.select_display(&disp_id);
            },
            move || {
                stack_ports.set_visible_child_name("ports");
            },
        ))
    };

    stack.add_titled_with_icon(
        &overview.widget,
        Some("overview"),
        "Overview",
        "view-grid-symbolic",
    );
    stack.add_titled_with_icon(
        &usb_view.widget,
        Some("usb"),
        "USB",
        "usb-disk-symbolic",
    );
    stack.add_titled_with_icon(
        &display_view.widget,
        Some("displays"),
        "Displays",
        "video-display-symbolic",
    );
    stack.add_titled_with_icon(
        &ports_view.widget,
        Some("ports"),
        "Ports",
        "network-wired-symbolic",
    );
    stack.add_titled_with_icon(
        &events_view.widget,
        Some("events"),
        "Events",
        "document-open-recent-symbolic",
    );

    let switcher = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();

    let window_title = adw::WindowTitle::builder().title("Pinout").build();

    let header = adw::HeaderBar::builder().title_widget(&switcher).build();

    let back_btn = Button::builder()
        .icon_name("go-previous-symbolic")
        .tooltip_text("Back")
        .visible(false)
        .build();
    header.pack_start(&back_btn);

    let refresh_btn = Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Rescan all ports and devices")
        .build();
    header.pack_start(&refresh_btn);

    // Export / Copy + About menu
    let export_section = gio::Menu::new();
    export_section.append(Some("Copy Markdown Report"), Some("win.copy-markdown"));
    export_section.append(Some("Export Markdown…"), Some("win.export-markdown"));
    export_section.append(Some("Export JSON…"), Some("win.export-json"));

    let app_section = gio::Menu::new();
    app_section.append(Some("About Pinout"), Some("win.about"));

    let menu = gio::Menu::new();
    menu.append_section(None, &export_section);
    menu.append_section(None, &app_section);

    let menu_btn = MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text("Main Menu")
        .build();
    header.pack_end(&menu_btn);

    let switcher_bar = adw::ViewSwitcherBar::builder()
        .stack(&stack)
        .reveal(false)
        .build();

    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_child(Some(&stack));

    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header);
    toolbar_view.set_content(Some(&toast_overlay));
    toolbar_view.add_bottom_bar(&switcher_bar);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Pinout")
        .width_request(360)
        .height_request(480)
        .default_width(1020)
        .default_height(740)
        .content(&toolbar_view)
        .build();

    let narrow_condition = adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        740.0,
        adw::LengthUnit::Sp,
    );
    let breakpoint = adw::Breakpoint::new(narrow_condition);
    breakpoint.add_setter(&switcher_bar, "reveal", Some(&true.to_value()));
    breakpoint.add_setter(&header, "title-widget", Some(&window_title.to_value()));
    breakpoint.add_setter(&usb_view.widget, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&display_view.widget, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(breakpoint);

    let sync_header = {
        let stack_c = stack.clone();
        let usb_split = usb_view.widget.clone();
        let usb_page = usb_view.content_page.clone();
        let disp_split = display_view.widget.clone();
        let disp_page = display_view.content_page.clone();
        let back_c = back_btn.clone();
        let refresh_c = refresh_btn.clone();
        let title_c = window_title.clone();
        Rc::new(move || {
            let page_name = stack_c.visible_child_name();
            let detail_title = match page_name.as_deref() {
                Some("usb") if usb_split.is_collapsed() && usb_split.shows_content() => {
                    Some(usb_page.title().to_string())
                }
                Some("displays") if disp_split.is_collapsed() && disp_split.shows_content() => {
                    Some(disp_page.title().to_string())
                }
                _ => None,
            };

            if let Some(t) = detail_title {
                back_c.set_visible(true);
                refresh_c.set_visible(false);
                title_c.set_title(&t);
            } else {
                back_c.set_visible(false);
                refresh_c.set_visible(true);
                title_c.set_title("Pinout");
            }
        })
    };

    {
        let s = Rc::clone(&sync_header);
        stack.connect_visible_child_name_notify(move |_| s());
    }
    {
        let s = Rc::clone(&sync_header);
        usb_view.widget.connect_collapsed_notify(move |_| s());
    }
    {
        let s = Rc::clone(&sync_header);
        usb_view.widget.connect_show_content_notify(move |_| s());
    }
    {
        let s = Rc::clone(&sync_header);
        usb_view.content_page.connect_title_notify(move |_| s());
    }
    {
        let s = Rc::clone(&sync_header);
        display_view.widget.connect_collapsed_notify(move |_| s());
    }
    {
        let s = Rc::clone(&sync_header);
        display_view.widget.connect_show_content_notify(move |_| s());
    }
    {
        let s = Rc::clone(&sync_header);
        display_view.content_page.connect_title_notify(move |_| s());
    }

    {
        let stack_c = stack.clone();
        let usb_split = usb_view.widget.clone();
        let disp_split = display_view.widget.clone();
        back_btn.connect_clicked(move |_| match stack_c.visible_child_name().as_deref() {
            Some("usb") => usb_split.set_show_content(false),
            Some("displays") => disp_split.set_show_content(false),
            _ => {}
        });
    }

    // Initial scan shared via a single `Rc<SystemSnapshot>` across all views.
    let initial = Rc::new(if demo_mode {
        demo::demo_snapshot()
    } else {
        scan_system_with_store(&mut port_store.borrow_mut())
    });
    overview.update(&initial);
    usb_view.update(Rc::clone(&initial));
    display_view.update(Rc::clone(&initial));
    ports_view.update(&initial);
    if demo_mode {
        events_view.push_events(demo::demo_events());
    }

    let current_snapshot: Rc<RefCell<Rc<SystemSnapshot>>> = Rc::new(RefCell::new(initial));
    let scan_in_flight = Rc::new(Cell::new(false));
    let queued_mask = Rc::new(Cell::new(ScanMask::EMPTY));
    let queued_hotplug = Rc::new(Cell::new(false));

    let do_refresh: Rc<dyn Fn(ScanMask, bool)> = {
        let current_snapshot = Rc::clone(&current_snapshot);
        let port_store = Rc::clone(&port_store);
        let overview = Rc::clone(&overview);
        let usb_view = Rc::clone(&usb_view);
        let display_view = Rc::clone(&display_view);
        let ports_view = Rc::clone(&ports_view);
        let events_view = Rc::clone(&events_view);
        let toast_overlay = toast_overlay.clone();
        let scan_in_flight = Rc::clone(&scan_in_flight);
        let queued_mask = Rc::clone(&queued_mask);
        let queued_hotplug = Rc::clone(&queued_hotplug);
        let self_slot: RefreshHook = Rc::new(RefCell::new(None));
        let self_slot_init = Rc::clone(&self_slot);

        let closure: Rc<dyn Fn(ScanMask, bool)> = Rc::new(move |mask: ScanMask, from_hotplug: bool| {
            if mask.is_empty() {
                return;
            }
            if demo_mode {
                let next = Rc::new(demo::demo_snapshot());
                let diff = diff_snapshots(&current_snapshot.borrow(), &next);
                overview.update(&next);
                if mask.has_usb() {
                    usb_view.update(Rc::clone(&next));
                }
                if mask.has_display() {
                    display_view.update(Rc::clone(&next));
                }
                if mask.has_ports() {
                    ports_view.update(&next);
                }
                if !diff.is_empty() {
                    events_view.push_events(diff);
                }
                *current_snapshot.borrow_mut() = next;
                return;
            }

            if scan_in_flight.get() {
                queued_mask.set(queued_mask.get().union(mask));
                queued_hotplug.set(queued_hotplug.get() || from_hotplug);
                return;
            }

            scan_in_flight.set(true);
            let prev_for_worker = (**current_snapshot.borrow()).clone();
            let mut store_for_worker = port_store.borrow().clone();

            let current_snapshot = Rc::clone(&current_snapshot);
            let port_store = Rc::clone(&port_store);
            let overview = Rc::clone(&overview);
            let usb_view = Rc::clone(&usb_view);
            let display_view = Rc::clone(&display_view);
            let ports_view = Rc::clone(&ports_view);
            let events_view = Rc::clone(&events_view);
            let toast_overlay = toast_overlay.clone();
            let scan_in_flight = Rc::clone(&scan_in_flight);
            let queued_mask = Rc::clone(&queued_mask);
            let queued_hotplug = Rc::clone(&queued_hotplug);
            let self_slot = Rc::clone(&self_slot);

            glib::MainContext::default().spawn_local(async move {
                let res = gio::spawn_blocking(move || {
                    let next = rescan_snapshot(&prev_for_worker, mask, &mut store_for_worker);
                    (next, store_for_worker)
                })
                .await;

                if let Ok((next_val, updated_store)) = res {
                    let next = Rc::new(next_val);
                    let diff = diff_snapshots(&current_snapshot.borrow(), &next);
                    *port_store.borrow_mut() = updated_store;

                    overview.update(&next);
                    if mask.has_usb() {
                        usb_view.update(Rc::clone(&next));
                    }
                    if mask.has_display() {
                        display_view.update(Rc::clone(&next));
                    }
                    if mask.has_ports() {
                        ports_view.update(&next);
                    }

                    if !diff.is_empty() {
                        if from_hotplug {
                            let msg = if diff.len() == 1 {
                                diff[0].summary.clone()
                            } else {
                                format!("{} port changes detected", diff.len())
                            };
                            toast_overlay.add_toast(adw::Toast::new(&esc(&msg)));
                        }
                        events_view.push_events(diff);
                    }
                    *current_snapshot.borrow_mut() = next;
                }

                scan_in_flight.set(false);
                let pending = queued_mask.replace(ScanMask::EMPTY);
                let pending_hotplug = queued_hotplug.replace(false);
                if !pending.is_empty()
                    && let Some(cb) = self_slot.borrow().as_ref()
                {
                    cb(pending, pending_hotplug);
                }
            });
        });

        *self_slot_init.borrow_mut() = Some(Rc::clone(&closure));
        closure
    };
    *refresh_hook.borrow_mut() = Some(Rc::clone(&do_refresh));

    {
        let do_refresh = Rc::clone(&do_refresh);
        let toast_overlay = toast_overlay.clone();
        refresh_btn.connect_clicked(move |_| {
            do_refresh(ScanMask::ALL, false);
            toast_overlay.add_toast(adw::Toast::new("Ports and devices rescanned"));
        });
    }

    {
        let snap_ref = Rc::clone(&current_snapshot);
        let toast = toast_overlay.clone();
        let win_c = window.clone();
        let action_copy = gio::SimpleAction::new("copy-markdown", None);
        action_copy.connect_activate(move |_, _| {
            let md = snapshot_to_markdown(&snap_ref.borrow());
            win_c.clipboard().set_text(&md);
            toast.add_toast(adw::Toast::new("Markdown report copied to clipboard"));
        });
        window.add_action(&action_copy);
    }

    {
        let snap_ref = Rc::clone(&current_snapshot);
        let toast = toast_overlay.clone();
        let win_c = window.clone();
        let action_md = gio::SimpleAction::new("export-markdown", None);
        action_md.connect_activate(move |_, _| {
            let md = snapshot_to_markdown(&snap_ref.borrow());
            save_text_dialog(&win_c, &toast, "pinout-report.md", md);
        });
        window.add_action(&action_md);
    }

    {
        let snap_ref = Rc::clone(&current_snapshot);
        let toast = toast_overlay.clone();
        let win_c = window.clone();
        let action_json = gio::SimpleAction::new("export-json", None);
        action_json.connect_activate(move |_, _| {
            if let Ok(json) = snapshot_to_json(&snap_ref.borrow()) {
                save_text_dialog(&win_c, &toast, "pinout-report.json", json);
            }
        });
        window.add_action(&action_json);
    }

    {
        let win_c = window.clone();
        let action_about = gio::SimpleAction::new("about", None);
        action_about.connect_activate(move |_, _| {
            let about = adw::AboutDialog::builder()
                .application_name("Pinout")
                .application_icon("io.github.irelandqlan.Pinout")
                .version(env!("CARGO_PKG_VERSION"))
                .comments(
                    "Deep Linux hardware port inspector for USB topology, speeds, power budgets, \
                     USB-C Power Delivery, cable E-Markers, Thunderbolt/USB4, and Display outputs.",
                )
                .license_type(gtk4::License::MitX11)
                .developer_name("irelandqlan")
                .website("https://github.com/irelandqlan/pinout")
                .issue_url("https://github.com/irelandqlan/pinout/issues")
                .build();
            about.present(Some(&win_c));
        });
        window.add_action(&action_about);
    }

    // Event-driven kernel uevent watch directly on the GLib main loop:
    // zero extra OS threads, zero idle polling timers, automatic debounce.
    if !demo_mode
        && let Some(fd) = open_uevent_socket()
    {
        let raw_fd = fd.as_raw_fd();
        let pending_mask = Rc::new(Cell::new(ScanMask::EMPTY));
        let debounce_scheduled = Rc::new(Cell::new(false));
        let do_refresh = Rc::clone(&do_refresh);
        let source_id = glib::unix_fd_add_local(raw_fd, glib::IOCondition::IN, move |_, cond| {
            // Keep `fd` owned by this closure so the socket stays open while watched.
            let _keep_alive = &fd;
            if cond.intersects(glib::IOCondition::ERR | glib::IOCondition::HUP | glib::IOCondition::NVAL)
            {
                return glib::ControlFlow::Break;
            }
            let mask = drain_relevant_uevents(&fd);
            if !mask.is_empty() {
                pending_mask.set(pending_mask.get().union(mask));
                if !debounce_scheduled.get() {
                    debounce_scheduled.set(true);
                    let mask_c = Rc::clone(&pending_mask);
                    let sched_c = Rc::clone(&debounce_scheduled);
                    let refresh_c = Rc::clone(&do_refresh);
                    glib::timeout_add_local_once(Duration::from_millis(220), move || {
                        sched_c.set(false);
                        let combined = mask_c.replace(ScanMask::EMPTY);
                        refresh_c(combined, true);
                    });
                }
            }
            glib::ControlFlow::Continue
        });
        let source_id_cell = RefCell::new(Some(source_id));
        window.connect_destroy(move |_| {
            if let Some(id) = source_id_cell.borrow_mut().take() {
                id.remove();
            }
        });
    }

    window
}

fn save_text_dialog(
    window: &adw::ApplicationWindow,
    toast_overlay: &adw::ToastOverlay,
    suggested_name: &str,
    content: String,
) {
    let dialog = FileDialog::builder()
        .title("Export Pinout Report")
        .initial_name(suggested_name)
        .build();
    let toast = toast_overlay.clone();
    dialog.save(Some(window), gio::Cancellable::NONE, move |res| {
        if let Ok(file) = res
            && let Some(path) = file.path()
        {
            match fs::write(&path, content.as_bytes()) {
                Ok(_) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "report".to_string());
                    toast.add_toast(adw::Toast::new(&esc(&format!("Saved {name}"))));
                }
                Err(e) => {
                    toast.add_toast(adw::Toast::new(&esc(&format!("Export failed: {e}"))));
                }
            }
        }
    });
}
