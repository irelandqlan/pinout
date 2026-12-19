use crate::backend::demo;
use crate::backend::export::{snapshot_to_json, snapshot_to_markdown};
use crate::backend::model::SystemSnapshot;
use crate::backend::monitor::{diff_snapshots, spawn_uevent_monitor};
use crate::backend::scan_system;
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
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

pub fn load_css() {
    let provider = CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        // Register bundled symbolic icons (works from any cwd, native or Flatpak)
        let icons_dir = std::env::temp_dir()
            .join("pinout-icons")
            .join("hicolor")
            .join("scalable")
            .join("actions");
        if fs::create_dir_all(&icons_dir).is_ok() {
            let bundled: &[(&str, &[u8])] = &[
                (
                    "filter-symbolic.svg",
                    include_bytes!("../../data/icons/filter-symbolic.svg"),
                ),
                (
                    "usb-disk-symbolic.svg",
                    include_bytes!("../../data/icons/usb-disk-symbolic.svg"),
                ),
                (
                    "stereo-jack-symbolic.svg",
                    include_bytes!("../../data/icons/stereo-jack-symbolic.svg"),
                ),
                (
                    "thunderbolt-symbolic.svg",
                    include_bytes!("../../data/icons/thunderbolt-symbolic.svg"),
                ),
            ];
            for (name, bytes) in bundled {
                let target = icons_dir.join(name);
                if fs::read(&target).ok().as_deref() != Some(*bytes) {
                    let _ = fs::write(&target, bytes);
                }
            }
            let theme = gtk4::IconTheme::for_display(&display);
            theme.add_search_path(std::env::temp_dir().join("pinout-icons"));
        }
    }
}

pub fn build_window(app: &adw::Application, demo_mode: bool) -> adw::ApplicationWindow {
    let stack = adw::ViewStack::new();
    let refresh_hook: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));

    let usb_view = {
        let hook_c = Rc::clone(&refresh_hook);
        Rc::new(UsbView::new(move |storage_key, nickname| {
            if !demo_mode {
                let mut store = PortStore::load();
                store.set_nickname(&storage_key, nickname);
            }
            if let Some(cb) = hook_c.borrow().as_ref() {
                cb(false);
            }
        }))
    };
    let display_view = Rc::new(DisplayView::new());
    let ports_view = Rc::new(PortsView::new());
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

    stack
        .add_titled_with_icon(
            &overview.widget,
            Some("overview"),
            "Overview",
            "view-grid-symbolic",
        );
    stack
        .add_titled_with_icon(
            &usb_view.widget,
            Some("usb"),
            "USB",
            "usb-disk-symbolic",
        );
    stack
        .add_titled_with_icon(
            &display_view.widget,
            Some("displays"),
            "Displays",
            "video-display-symbolic",
        );
    stack
        .add_titled_with_icon(
            &ports_view.widget,
            Some("ports"),
            "Ports",
            "network-wired-symbolic",
        );
    stack
        .add_titled_with_icon(
            &events_view.widget,
            Some("events"),
            "Events",
            "document-open-recent-symbolic",
        );

    let switcher = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();

    let window_title = adw::WindowTitle::builder()
        .title("Pinout")
        .build();

    let header = adw::HeaderBar::builder()
        .title_widget(&switcher)
        .build();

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

    // Adaptive GNOME HIG Breakpoint (narrow / thin screens <= 740sp):
    // 1. Move navigation tabs to the bottom ViewSwitcherBar, keeping top bar clean (Refresh + Title + Menu)
    // 2. Collapse USB & Display NavigationSplitViews so sidebar fills width and clicking opens detail + Back button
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

    // Sync the single top HeaderBar with collapsed detail pages (GNOME Settings style:
    // Back button + selected item title take over the main HeaderBar with zero double headers!)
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

    // Back button pops out of the active collapsed detail view back to the list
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

    // Initial scan (or full privacy-safe demo snapshot when launched with --demo)
    let initial = if demo_mode {
        demo::demo_snapshot()
    } else {
        scan_system()
    };
    overview.update(&initial);
    usb_view.update(&initial);
    display_view.update(&initial);
    ports_view.update(&initial);
    if demo_mode {
        events_view.push_events(demo::demo_events());
    }

    let current_snapshot: Rc<RefCell<SystemSnapshot>> = Rc::new(RefCell::new(initial));

    // Helper closure to rescan & update all views
    let do_refresh = {
        let current_snapshot = Rc::clone(&current_snapshot);
        let overview = Rc::clone(&overview);
        let usb_view = Rc::clone(&usb_view);
        let display_view = Rc::clone(&display_view);
        let ports_view = Rc::clone(&ports_view);
        let events_view = Rc::clone(&events_view);
        let toast_overlay = toast_overlay.clone();
        Rc::new(move |from_hotplug: bool| {
            let next = if demo_mode {
                demo::demo_snapshot()
            } else {
                scan_system()
            };
            let diff = {
                let prev = current_snapshot.borrow();
                diff_snapshots(&prev, &next)
            };
            overview.update(&next);
            usb_view.update(&next);
            display_view.update(&next);
            ports_view.update(&next);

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
        })
    };
    *refresh_hook.borrow_mut() = Some(Rc::clone(&do_refresh) as Rc<dyn Fn(bool)>);

    // Manual Refresh button
    {
        let do_refresh = Rc::clone(&do_refresh);
        let toast_overlay = toast_overlay.clone();
        refresh_btn.connect_clicked(move |_| {
            do_refresh(false);
            toast_overlay.add_toast(adw::Toast::new("Ports and devices rescanned"));
        });
    }

    // Window actions: copy-markdown, export-markdown, export-json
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

    // About Pinout dialog (native AdwAboutDialog)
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

    // Live kernel uevent hotplug monitor (disabled in --demo mode so screenshots stay stable)
    if !demo_mode {
        let (tx, rx) = mpsc::channel::<String>();
        spawn_uevent_monitor(tx);
        let do_refresh = Rc::clone(&do_refresh);
        glib::timeout_add_local(Duration::from_millis(250), move || {
            let mut got_event = false;
            while rx.try_recv().is_ok() {
                got_event = true;
            }
            if got_event {
                do_refresh(true);
            }
            glib::ControlFlow::Continue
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
        if let Ok(file) = res {
            if let Some(path) = file.path() {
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
        }
    });
}
