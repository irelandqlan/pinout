<div align="center">
  <img src="data/io.github.irelandqlan.Pinout.svg" width="120" height="120" alt="Pinout Logo">

  # Pinout

  A GTK4 and Libadwaita hardware port and cable inspector for the Linux desktop.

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
    <a href="#known-limitations-and-todos">Limitations</a> &bull;
    <a href="CONTRIBUTING.md">Contributing</a> &bull;
    <a href="https://github.com/irelandqlan/pinout/issues">Issues</a>
  </p>

  <!-- Drop a screenshot at docs/screenshots/readme/screenshot-combined.png and uncomment:
  <img src="docs/screenshots/readme/screenshot-combined.png" alt="Pinout Preview" width="850">
  -->
</div>

<br>

> [!NOTE]
> Pinout reads directly from Linux kernel interfaces (`/sys`, `/proc/asound`, `NETLINK_KOBJECT_UEVENT`, and host `usb.ids` / `pci.ids`). Because of that, the Flatpak requires broad read/device permissions (`--device=all`, `--share=network`, `--filesystem=host:ro`) and is intended for local or GitHub Release distribution rather than Flathub.

> [!WARNING]
> Some hardware details simply aren't exposed by standard Linux kernel drivers — for example, motherboard PCB retimer caps (5 Gbps vs. 10 Gbps on ports sharing a 10 Gbps controller) or proprietary resistor-based USB charging above the USB spec limit. Pinout labels those clearly and adds info popups explaining what the kernel can and cannot see.

## About

**Pinout** is a native Linux port inspector inspired by tools like *whatcable-linux*, built for the GNOME desktop.

Instead of focusing on general CPU/RAM/GPU specs that dozens of other apps already cover, Pinout focuses on **what's plugged into your machine and what ports are still open** — USB sockets, USB-C Power Delivery and cables, Thunderbolt/USB4, Display outputs, Ethernet/Wi-Fi, 3.5mm/Optical audio jacks, M.2/NVMe PCIe routes, and SATA ports.

## Features

- **Overview**: Responsive summary cards, automatic diagnostics/bottleneck checks, connected USB devices and displays (clickable to jump straight to details), and a compact summary of open ports.
- **Physical USB Sockets**: Merges paired USB 2.0 and USB 3.x logical root-hub ports (via sysfs `peer`) into single physical sockets, with search and filters (`All`, `Connected`, `Empty`, `Hubs`). Shows negotiated speed, **Controller Max Speed** vs. persistent **Verified Port Speed**, **USB Spec Power Output**, custom port nicknames (saved to `~/.local/share/pinout/ports.json`), VID:PID (`usb.ids`), lanes, `bMaxPower`, runtime PM, interfaces/endpoints/drivers, `/dev/*` nodes, parsed binary USB descriptors (including BOS SuperSpeed capabilities), and raw sysfs attributes.
- **USB-C & Thunderbolt / USB4**: Reads `/sys/class/typec`, `/sys/class/power_supply`, and `/sys/bus/thunderbolt` for roles, orientation, live V/A/W telemetry, Source/Sink PDOs, decoded Cable E-Marker speed/current/EPR ratings, Alt Modes, and Thunderbolt/USB4 link speeds and lanes.
- **Displays (Connected & Unplugged)**: Reads `/sys/class/drm/card*-*` across all GPUs with pure-Rust EDID 1.4 and CTA-861 parsing (manufacturer, model, serial, manufacture date, physical dimensions, native timing, bit depth, HDR/audio flags, and supported modes).
- **Network, Audio & Storage Ports**:
  - **Ethernet & Wi-Fi**: Hardware adapters from `/sys/class/net` with link speed, duplex, MAC, MTU, driver, and 10/100 Mbps cable bottleneck warnings.
  - **Audio Jacks**: 3.5mm analog jacks and optical S/PDIF from `/proc/asound/card*/codec#*` with color coding, Front/Rear location, and live plug-in detection via `amixer`.
  - **M.2 / NVMe Slots**: Walks the full upstream PCIe bridge chain to report **CPU-Direct vs. Via Chipset**, negotiated vs. drive max vs. true end-to-end path max, and the exact bottleneck PCIe port address.
  - **SATA Ports**: Occupied drives (model, capacity, `/dev/sdX`, link speed, firmware, NCQ queue depth) and empty AHCI ports.
- **Live Hotplug Timeline**: Monitors Linux `NETLINK_KOBJECT_UEVENT` in real time for USB, Display, USB-C, Network, and Audio jack changes.
- **Export & CLI**: Copy or save Markdown/JSON reports from the app menu, or run headlessly with `--dump-markdown` / `--dump-json`.
- **Adaptive UI**: Follows GNOME HIG closely and scales down to narrow widths (`360px`) — collapsing split views into Settings-style drill-down navigation and moving tabs to a bottom switcher bar.
- **Demo Mode**: Run with `--demo` (or `just demo`) for privacy-safe simulated data across every tab when taking screenshots.

## Known Limitations and TODOs

- **Flatpak Audio Jack Sensing**: 3.5mm audio jacks currently report `Unknown` plug-in state inside the Flatpak because `org.gnome.Platform//50` doesn't ship `amixer` (native builds use the host's `amixer` automatically). Bundling `alsa-utils` as a Flatpak module is a possible future improvement.
- **Per-Port USB Speed Caps & Connector Types**: Linux exposes host-controller max speed rather than individual motherboard trace/retimer limits or Type-A vs. Type-C wiring on non-UCSI ports. Pinout works around this by remembering the highest verified speed observed per physical port and letting you nickname ports.
- **USB-C / Thunderbolt Hardware**: On desktops without `/sys/class/typec` or `/sys/bus/thunderbolt`, the USB-C tab stays empty unless launched with `--demo`.

## Architecture

- **Language**: [Rust](https://www.rust-lang.org/) (Edition 2024)
- **UI**: [GTK4](https://gtk.org/) + [Libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/)
- **System Inspection**: Direct Linux `sysfs`, `/proc/asound`, `NETLINK_KOBJECT_UEVENT` (`libc`), pure-Rust EDID/descriptor/VDO parsers, and optional `amixer`
- **Data & Serialization**: `serde`, `serde_json`, `chrono`

## Installation

### Flatpak (Recommended)

Download the latest `.flatpak` bundle from the [GitHub Releases](https://github.com/irelandqlan/pinout/releases/latest) page and install it (requires Flathub for the `org.gnome.Platform//50` runtime, which Flatpak will pull automatically):

```bash
flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install io.github.irelandqlan.Pinout.flatpak
```

Or build and install locally from source with `just`:

```bash
just flatpak-build
just flatpak-run
```

### Native

On Fedora:

```bash
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel cargo rust alsa-utils hwdata
just run        # or: cargo run --release
just demo       # privacy-safe simulated data for screenshots
just test       # run unit tests
```

Headless CLI export:

```bash
cargo run -- --dump-markdown
cargo run -- --dump-json
cargo run -- --demo --dump-markdown
```

## License & Contributing

- **License:** Pinout is licensed under the [MIT License](LICENSE).
- **Contributing:** Interested in helping out? Check out [CONTRIBUTING.md](CONTRIBUTING.md).

## AI

AI was used heavily in the development of this project. Pinout only reads local system hardware metadata (no network requests, no accounts, no telemetry), and the codebase is small and easy to audit yourself — feel free to read through `src/` and decide for yourself.
