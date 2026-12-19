mod backend;
mod ui;

use gtk4::prelude::*;
use libadwaita as adw;
use std::env;

const APP_ID: &str = "io.github.irelandqlan.Pinout";

fn main() {
    let args: Vec<String> = env::args().collect();
    let demo_mode = args.iter().any(|a| a == "--demo");

    if args.iter().any(|a| a == "--dump-json") {
        let snap = if demo_mode {
            backend::demo::demo_snapshot()
        } else {
            backend::scan_system()
        };
        match backend::export::snapshot_to_json(&snap) {
            Ok(json) => println!("{json}"),
            Err(e) => {
                eprintln!("Failed to serialize snapshot: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--dump-markdown") {
        let snap = if demo_mode {
            backend::demo::demo_snapshot()
        } else {
            backend::scan_system()
        };
        println!("{}", backend::export::snapshot_to_markdown(&snap));
        return;
    }

    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_startup(|_| {
        ui::window::load_css();
    });

    app.connect_activate(move |app| {
        let window = ui::window::build_window(app, demo_mode);
        window.present();
    });

    // Pass only argv[0] to GTK so custom CLI flags like --demo aren't rejected by GApplication
    app.run_with_args(&args[..1]);
}
