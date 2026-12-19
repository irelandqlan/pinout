# Pinout

A native Linux **GTK4 + Libadwaita** desktop app (written in Rust) for deep inspection of every physical port and connected device on your system — USB, USB-C Power Delivery, Thunderbolt/USB4, Display outputs, Network adapters, Audio jacks, M.2/NVMe slots, and SATA ports.

## Features

- **Overview**: Responsive summary cards, automatic diagnostics/bottleneck checks, connected USB devices and displays (clickable to jump straight to details), and a compact summary of open ports.
- **USB**: Organizes physical sockets (merging paired USB 2.0 / USB 3.x peer ports via sysfs `peer`), with search & filters (`All`, `Connected`, `Empty`, `Hubs`). Shows negotiated speed, **Controller Max Speed** vs. persistent **Verified Port Speed**, **USB Spec Power Output**, custom port nicknames (`~/.local/share/pinout/ports.json`), VID:PID (`usb.ids`), lanes, `bMaxPower`, runtime PM, interfaces/endpoints/drivers, `/dev/*` nodes, parsed binary USB descriptors (including BOS SuperSpeed capabilities), and raw sysfs attributes.
- **USB-C & Thunderbolt / USB4**: Reads `/sys/class/typec`, `/sys/class/power_supply`, and `/sys/bus/thunderbolt` for roles, orientation, live V/A/W telemetry, Source/Sink PDOs, decoded Cable E-Marker speed/current/EPR ratings, Alt Modes, and Thunderbolt/USB4 link speeds & lanes.
- **Displays**: Reads `/sys/class/drm/card*-*` for **both connected and unplugged display outputs** across all GPUs, with pure-Rust EDID 1.4 / CTA-861 parsing (manufacturer, model, serial, manufacture date, physical dimensions, native timing, bit depth, HDR/audio capabilities, and supported modes).
- **Ports (Network, Audio & Storage)**:
  - **Ethernet & Wi-Fi**: Real hardware adapters from `/sys/class/net` with link speed, duplex, MAC, MTU, driver, and 10/100 Mbps cable bottleneck warnings.
  - **Audio Jacks**: 3.5mm analog jacks and optical S/PDIF from `/proc/asound/card*/codec#*` with color coding, Front/Rear location, and live plug-in detection via `amixer`.
  - **M.2 / NVMe Slots**: Walks the **entire upstream PCIe bridge chain** to report **CPU-Direct vs. Via Chipset**, negotiated vs. drive max vs. true end-to-end path max, and bottleneck PCIe port address.
  - **SATA Ports**: Occupied drives (model, capacity, `/dev/sdX`, link speed, firmware, NCQ queue depth) and empty AHCI ports.
- **Events & Exports**: Monitors Linux `NETLINK_KOBJECT_UEVENT` in real time for USB, Display, USB-C, Network, and Audio jack changes, and exports full Markdown or JSON reports.
- **Adaptive GNOME HIG Layout**: Works smoothly down to `360px` wide — collapsing split views into GNOME Settings–style drill-down navigation and moving tabs to a bottom `ViewSwitcherBar`.

## Commands (`just`)

```bash
just run              # Run locally
just demo             # Run with privacy-safe simulated data (for screenshots)
just test             # Run unit tests
just build-release    # Build optimized release binary
just flatpak-build    # Build & install Flatpak locally
just flatpak-run      # Launch installed Flatpak
just flatpak-bundle   # Create standalone .flatpak bundle
```

Headless CLI flags:

```bash
cargo run -- --dump-markdown
cargo run -- --dump-json
cargo run -- --demo --dump-markdown
```

## Flatpak Note

Because Pinout inspects low-level kernel hardware interfaces (`sysfs`, `/proc/asound`, `usb.ids`/`pci.ids`, and `NETLINK_KOBJECT_UEVENT`), the Flatpak manifest requests `--device=all`, `--share=network`, and `--filesystem=host:ro`. It is intended for local/GitHub Release distribution rather than Flathub.

*(Note: 3.5mm audio jack plug-in sensing shows `Unknown` inside the Flatpak unless `alsa-utils` / `amixer` is present in the runtime; native builds use the host's `amixer` automatically.)*

## License

MIT — see [LICENSE](LICENSE).
