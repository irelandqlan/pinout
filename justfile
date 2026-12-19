# Pinout justfile
# Daily development recipes + modular packaging and release workflows.

mod flatpak 'just/flatpak.just'
mod release 'just/release.just'

# List available recipes and submodules
default:
    @just --list --list-submodules

# ── Daily Development ────────────────────────────────────────────────────────

# Run Pinout locally with cargo
run *args:
    cargo run -- {{args}}

# Run Pinout in full demo / screenshot mode
demo:
    cargo run -- --demo

# Fast compiler check
check:
    cargo check

# Run all unit tests
test:
    cargo test

# Build optimized release binary
build:
    cargo build --release

# Safely pull latest commits with rebase on the current branch
sync:
    git pull --rebase origin $(git rev-parse --abbrev-ref HEAD)
