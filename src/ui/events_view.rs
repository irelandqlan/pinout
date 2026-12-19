use crate::backend::model::{EventKind, HotplugEvent, plural};
use crate::ui::helpers::{clear_box, esc, pill_label};
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, Orientation, PolicyType, ScrolledWindow};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

const MAX_EVENTS: usize = 200;

pub struct EventsView {
    pub widget: ScrolledWindow,
    content: GtkBox,
    events: Rc<RefCell<VecDeque<HotplugEvent>>>,
}

impl EventsView {
    pub fn new() -> Self {
        let content = GtkBox::new(Orientation::Vertical, 16);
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

        let events = Rc::new(RefCell::new(VecDeque::new()));
        let view = Self {
            widget,
            content,
            events,
        };
        view.render();
        view
    }

    pub fn push_events(&self, new_events: Vec<HotplugEvent>) {
        if new_events.is_empty() {
            return;
        }
        {
            let mut list = self.events.borrow_mut();
            for ev in new_events {
                list.push_front(ev);
            }
            list.truncate(MAX_EVENTS);
        }
        self.render();
    }

    fn render(&self) {
        clear_box(&self.content);
        let list = self.events.borrow();

        if list.is_empty() {
            let status = adw::StatusPage::builder()
                .icon_name("document-open-recent-symbolic")
                .title("Listening for Live Hotplug Events")
                .description(
                    "Plug or unplug any USB device, cable, USB-C charger, or display.\n\
                     Pinout monitors Linux kernel uevents in real time and logs every change here.",
                )
                .build();
            self.content.append(&status);
            return;
        }

        let clear_btn = Button::with_label("Clear Log");
        clear_btn.add_css_class("flat");
        {
            let events_c = Rc::clone(&self.events);
            let content_c = self.content.clone();
            clear_btn.connect_clicked(move |_| {
                events_c.borrow_mut().clear();
                clear_box(&content_c);
                let status = adw::StatusPage::builder()
                    .icon_name("document-open-recent-symbolic")
                    .title("Event Log Cleared")
                    .description("Still listening for live hotplug events…")
                    .build();
                content_c.append(&status);
            });
        }

        let grp = adw::PreferencesGroup::builder()
            .title(format!(
                "Hotplug Timeline ({} {})",
                list.len(),
                plural(list.len(), "event", "events")
            ))
            .header_suffix(&clear_btn)
            .build();

        for ev in list.iter() {
            let time_str = ev.timestamp.format("%H:%M:%S").to_string();
            let row = adw::ActionRow::builder()
                .title(esc(&ev.summary))
                .subtitle(esc(&format!("{time_str} • {} • {}", ev.subsystem, ev.details)))
                .build();

            let badge = match ev.kind {
                EventKind::Connected => pill_label("PLUGGED IN", "badge-connected"),
                EventKind::Disconnected => pill_label("UNPLUGGED", "badge-critical"),
                EventKind::Changed => pill_label("CHANGED", "badge-info"),
            };
            row.add_suffix(&badge);
            grp.add(&row);
        }

        self.content.append(&grp);
    }
}
