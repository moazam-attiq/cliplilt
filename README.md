# ClipLilt

Copy text on one device and paste it on another, across Mac, Windows and iPhone, with no shared Apple Account and no cloud server.

**Status:** early development. A Python prototype proved the idea between an iPhone and a Mac. The Mac menu bar app that replaces it is built and being checked with a real iPhone.

- [Blueprint](docs/BLUEPRINT.md): design, API, security and milestones
- [Progress](docs/PROGRESS.md): what is done and what is next

## Build the Mac app

You need Rust 1.97 or newer, Node.js and Apple's Command Line Tools.

```bash
cd apps/desktop/src-tauri && npx @tauri-apps/cli@2.13.1 build --bundles app
```

The app is written to `target/release/bundle/macos/ClipLilt.app`. Move it to Applications and open it. Its menu bar icon has the Send and Receive URLs for two iPhone Shortcuts.

Both URLs contain a secret token, so do not share them. Traffic is plain HTTP for now, so use it only on Wi-Fi you trust.

## Run the checks

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The original Python server is in [prototype](prototype/cliplilt_server.py). It uses the same port, so run only one of them.
