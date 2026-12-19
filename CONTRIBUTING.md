# Contributing to Pinout

Thanks for contributing!

## Development Workflow

- Active development happens on `develop`; releases are merged into `master` and tagged `vX.Y.Z`.
- Run `just test` (or `cargo test`) before opening a pull request.
- Run `just demo` to test UI changes across all tabs with privacy-safe simulated data (USB, USB-C PD, Thunderbolt, Displays, Network, Audio jacks, NVMe, SATA, Diagnostics, and Events).
- Run `just flatpak-build` and `just flatpak-run` to verify the Flatpak package locally.

## Dependencies

On Fedora:

```bash
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel cargo rust
```

Optional runtime tools for live 3.5mm audio jack plug-in sensing (native builds): `alsa-utils` (`amixer`), and `hwdata` (`usb.ids` / `pci.ids`).
