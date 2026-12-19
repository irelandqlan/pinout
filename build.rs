use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let xml = manifest_dir.join("data/pinout.gresource.xml");
    let source_dir = manifest_dir.join("data");
    let target = out_dir.join("pinout.gresource");

    println!("cargo:rerun-if-changed={}", xml.display());
    for icon in [
        "filter-symbolic.svg",
        "usb-disk-symbolic.svg",
        "stereo-jack-symbolic.svg",
        "thunderbolt-symbolic.svg",
    ] {
        println!(
            "cargo:rerun-if-changed={}",
            source_dir.join("icons").join(icon).display()
        );
    }

    let status = Command::new("glib-compile-resources")
        .arg("--sourcedir")
        .arg(&source_dir)
        .arg("--target")
        .arg(&target)
        .arg(&xml)
        .status()
        .expect("Failed to run glib-compile-resources (is glib2-devel installed?)");

    if !status.success() {
        panic!("glib-compile-resources exited with status {status}");
    }
}
