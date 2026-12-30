# ClipLilt

Copy text on one device and paste it on another, across Mac, Windows and iPhone, with no shared Apple Account and no cloud server.

**Status:** early development. A Mac menu bar app moves text both ways between an iPhone and a Mac. Text also syncs by itself between a Mac and a Windows PC, but the Windows app is not tested on a real PC yet.

- [Blueprint](docs/BLUEPRINT.md): design, API, security and milestones
- [Progress](docs/PROGRESS.md): what is done and what is next

## Build the Mac app

You need Rust 1.97 or newer, Node.js and Apple's Command Line Tools.

```bash
cd apps/desktop/src-tauri && npx @tauri-apps/cli@2.13.1 build --bundles app
```

The app is written to `target/release/bundle/macos/ClipLilt.app`. Move it to Applications and open it. Then choose **Set Up iPhone…** from its menu bar icon, scan the two QR codes and build the [two Shortcuts](shortcuts/README.md).

Traffic is HTTPS, using a certificate your Mac creates and your iPhone trusts. That certificate can only vouch for `.local` names. Each iPhone has its own token, which gives access to your clipboard, so do not share it.

## History and devices

**History and Devices…** shows the last 200 clips copied on this computer or received from your other devices, with search. You can copy a clip again, clear everything, or remove a paired device.

History is stored unencrypted on each computer. ClipLilt skips copies that password managers mark as hidden, but it saves a password copied from an ordinary app or web page. **Pause** stops saving, sending and receiving until you turn it off.

## Windows and pairing

GitHub Actions builds the Windows installer on each push to `main`. Download it from the run's **ClipLilt-Windows** artifact. It isn't signed, so Windows warns before running it.

To connect two computers, choose **Pair a Computer…** on both, then type one computer's 8-digit code on the other. From then on, everything you copy on one is copied to the other, including passwords from apps that do not mark them as hidden. With three or more computers, pair each one with every other. The code is protected with the `spake2` library, which has had no independent security audit.

## Run the checks

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Debug builds use ports 18765 to 18767 and their own data, so they can run next to the installed app.

The original Python server is in [prototype](prototype/cliplilt_server.py). It uses plain HTTP and the old addresses, so it no longer works with the current Shortcuts.
