<div align="center">
  <img src="data/io.github.irelandqlan.Pinout.svg" width="120" height="120" alt="Pinout Logo">

  # Pinout

  A GTK4 and Libadwaita port and cable inspector for Linux.

  <p>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2024-ea6344?style=flat&logo=rust&logoColor=white" alt="Rust"></a>
    <a href="https://gtk.org/"><img src="https://img.shields.io/badge/GTK-4-3584e4?style=flat&logo=gnome&logoColor=white" alt="GTK4"></a>
    <a href="https://gnome.pages.gitlab.gnome.org/libadwaita/"><img src="https://img.shields.io/badge/Libadwaita-1.x-3584e4?style=flat" alt="Libadwaita"></a>
    <a href="https://flatpak.org/"><img src="https://img.shields.io/badge/Flatpak-GNOME_50-4b89dc?style=flat&logo=flatpak&logoColor=white" alt="Flatpak"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat" alt="License: MIT"></a>
  </p>

  <p>
    <a href="#installation">Install</a> &bull;
    <a href="#features">Features</a> &bull;
    <a href="#limitations">Limitations</a> &bull;
    <a href="docs/SCREENSHOTS.md">Screenshots</a> &bull;
    <a href="CONTRIBUTING.md">Contributing</a> &bull;
    <a href="https://github.com/irelandqlan/pinout/issues">Issues</a>
  </p>

  <a href="docs/SCREENSHOTS.md">
    <img src="docs/screenshots/readme/screenshot-combined.png" alt="Pinout Preview" width="850">
  </a>
</div>

Pinout shows what is plugged into your computer and which ports are still open. It is inspired by *whatcable-linux* and built with Rust, GTK4, and Libadwaita.

## Features

- **Overview**: Summary cards, bottleneck checks, and quick links to connected devices and open ports.
- **USB Ports**: Merges paired USB 2.0 and 3.x peer ports into single sockets. Includes search, filters (`All`, `Connected`, `Empty`, `Hubs`, `USB-C & TB`), persistent port nicknames, and verified max speeds.
- **USB-C & Thunderbolt**: Live power telemetry (V/A/W), roles, PDOs, cable E-Marker ratings, Alt Modes, and TB/USB4 link speeds.
- **Displays**: Connected and unplugged outputs across all GPUs with EDID 1.4 / CTA-861 details (model, size, native timing, bit depth, HDR, modes).
- **Network, Audio & Storage**:
  - Hardware Ethernet/Wi-Fi adapters with link speed and 10/100 Mbps cable warnings.
  - 3.5mm and optical S/PDIF jacks with live plug-in detection via ALSA ioctls (`amixer` fallback).
  - M.2 / NVMe drives with full PCIe chain inspection (CPU-direct vs. chipset and bottleneck port).
  - SATA ports with drive info, link speed, and NCQ queue depth.
- **Live Events**: Real-time hotplug log via Linux `NETLINK_KOBJECT_UEVENT`.
- **Export & CLI**: Copy or save Markdown/JSON reports from the app, or dump them headlessly with `--dump-markdown` and `--dump-json`.
- **Demo Mode**: Run with `--demo` for simulated data across all tabs (handy for screenshots).
- **Adaptive Layout**: Works down to narrow (`360px`) windows with collapsible split views and a bottom switcher bar.

## Installation

### Flatpak

Download the latest `.flatpak` bundle from [GitHub Releases](https://github.com/irelandqlan/pinout/releases/latest):

```bash
flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install io.github.irelandqlan.Pinout.flatpak
```

Or build it locally:

```bash
git clone https://github.com/irelandqlan/pinout.git
cd pinout

just flatpak build
just flatpak run
```

> **Permissions:** Pinout reads `/sys`, `/proc/asound`, `NETLINK_KOBJECT_UEVENT`, and host `usb.ids` / `pci.ids`, so the Flatpak uses `--device=all`, `--share=network`, and `--filesystem=host:ro`. It is distributed via GitHub Releases rather than Flathub.

### Native (Fedora)

```bash
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel cargo rust alsa-utils hwdata
git clone https://github.com/irelandqlan/pinout.git
cd pinout

just run        # or: cargo run --release
just demo       # simulated data
just test       # unit tests
```

Headless export:

```bash
cargo run -- --dump-markdown
cargo run -- --dump-json
cargo run -- --demo --dump-markdown
```

## Limitations

Linux kernel drivers do not expose everything about physical ports:

- **Per-port speed caps & connector shapes**: On non-UCSI ports, Linux only reports the host controller's max speed (not motherboard retimer limits or Type-A vs. Type-C wiring). Pinout works around this by saving the highest speed observed per port in `~/.local/share/pinout/ports.json` and letting you nickname ports.
- **Proprietary charging**: Resistor-based USB charging above the standard spec limit is not visible to Linux.
- **Missing hardware**: On desktops without `/sys/class/typec` or Thunderbolt controllers, those items are hidden from the USB tab unless using `--demo`.

## Tech Stack

- Rust, GTK4, Libadwaita
- Direct Linux `sysfs`, `/proc/asound`, `NETLINK_KOBJECT_UEVENT` (`libc`), pure-Rust EDID/descriptor/VDO parsers
- `serde`, `serde_json`, `chrono`

## License & Contributing

Licensed under the [MIT License](LICENSE). Contributions are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

## AI Disclosure

AI was used heavily to write this project. Pinout only reads local hardware metadata (no network requests, accounts, or telemetry), and the codebase is small enough to read and audit in `src/`.
