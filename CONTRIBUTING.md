# Contributing to NoiceCanceller

Thanks for your interest in contributing! **NoiceCanceller** is open source under the **GNU GPLv3** license (`LICENSE`).

## Repository Layout

```text
noice-canceller/
├── crates/
│   ├── audio-engine/    # Cross-platform pure-Rust DSP pipeline & cpal I/O
│   └── app/             # Cross-platform eframe/egui menu-bar UI & profiles
├── driver-macos/        # GPLv3 CoreAudio HAL virtual microphone (NoiceCanceller Mic)
├── scripts/             # Model fetch, app bundling, .pkg installer, uninstaller
├── assets/              # App icon (.icns/.png) and social preview banner
└── docs/                # Design specs, plans, and release/marketing copy
```

## Development Setup (macOS)

1. Install a recent stable Rust toolchain (1.95+ recommended; repo verified on `rustc 1.100.1`) and Xcode command-line tools.
2. Fetch the DeepFilterNet3 ONNX models (SHA-256 verified):
   ```bash
   ./scripts/fetch-models.sh
   ```
3. Run tests, lints, and formatting checks:
   ```bash
   cargo test --workspace
   cargo clippy --workspace --all-targets -- -D warnings
   cargo fmt --check
   ```
4. To test DSP changes offline against real mic recordings:
   ```bash
   cargo run --release -p audio-engine --example process_wav -- \
     --input raw.wav --output cleaned.wav
   ```
5. Build the standalone `.app` or `.pkg` installer:
   ```bash
   ./scripts/bundle-macos.sh
   ./scripts/build-pkg.sh
   ```

## Engineering Guidelines

- **Real-time audio safety:** Code running inside `cpal` callbacks (and ring buffer producer/consumer paths) must **never** allocate, lock mutexes, block, do disk I/O, or log.
- **No unfiltered global `log` subscriber:** `deep-filter-rt` logs internally on the DSP thread; do not add a global logger without filtering the `deep_filter_rt` target.
- **Monitor safety:** Headphone monitoring must always start OFF on launch, never be persisted as ON, and reject selecting the active virtual mic output.
- **Centralized branding:** Keep product names, bundle IDs, and UIDs in `crates/audio-engine/src/branding.rs` and `driver-macos/config.env`.
- **Cross-platform core:** Keep `crates/audio-engine` free of macOS-specific UI or driver code so Windows support can be added later without rewriting DSP or UI logic.
- **Trademark & license hygiene:** All code must remain GPLv3-compatible. Never reintroduce upstream BlackHole branding, logos, bundle IDs, or trademarks in `driver-macos/`.

## Submitting Pull Requests

- Keep PRs focused and small with clear tests covering behavioral changes.
- Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo fmt --check` before opening a PR.
- If changing `driver-macos/`, test `./driver-macos/install.sh --build-only` and run a trademark check across `driver-macos/`.
- Include hardware details (mic model, sample rate, macOS version, Apple Silicon vs Intel) when reporting audio quality or dropout issues.
