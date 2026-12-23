# Pinout justfile
# Daily development recipes + shared packaging and release workflows (shared/).

mod flatpak 'shared/just/flatpak.just'
mod release 'shared/just/release.just'
mod verify 'shared/just/verify.just'
import 'shared/just/common.just'

# List available recipes and submodules
default:
    @just --list --list-submodules

# ── App-specific Recipes ─────────────────────────────────────────────────────

# Run Pinout locally with cargo
run *args:
    cargo run -- {{args}}

# Run Pinout in full demo / screenshot mode
demo:
    cargo run -- --demo
