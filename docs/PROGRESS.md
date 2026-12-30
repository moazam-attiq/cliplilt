# Progress

Updated 30 December 2026.

## Current milestone

None in progress. Milestone 5 is done on the Mac. Next in the build order is Milestone 3, once the user says so.

Milestone 2 is on hold until a PC is available. The new Mac app is installed and the iPhone still works with it (confirmed 30 December 2026). GitHub Actions passes and builds the Windows installer, but the Windows app has not been opened on a real PC, so `m2` is not tagged.

## Done

- Milestone 0: the Python server and two Shortcuts move text both ways between iPhone and Mac (29 December 2026).
- Repo set up with the blueprint, the prototype and the project rules in `CLAUDE.md`.
- Milestone 1: after a restart, both Shortcuts work without opening Terminal (confirmed 29 December 2026, tag `m1`).
- Milestone 1 code: core server, Mac clipboard adapter and menu bar app. The built app returned the same status codes as the prototype for nine requests.
- Milestone 4: set up and checked on a real iPhone (confirmed 29 December 2026, tag `m4`).
- Milestone 4 code: certificates, phone tokens, HTTPS server, setup pages and setup window. macOS accepts the certificates.
- Milestone 2a: code pairing, trusted computers and the mutual TLS `/peer` connection, in `crates/core`. Tested between two devices on one Mac.
- Milestone 2b code: the Windows tray app, the pairing window and GitHub Actions. Its tests pass on Windows in GitHub Actions.
- Milestone 5 on the Mac: history, search, copy, clear, pause and removing an iPhone all checked on a real Mac and iPhone (confirmed 30 December 2026, tag `m5`).
- Milestone 5 code: history, the History and Devices window, and a Pause that is remembered.

## Next

1. Add the error steps from `shortcuts/README.md` to both Shortcuts on the iPhone and check that a refusal shows a message. A removed iPhone was refused, but the Shortcuts showed nothing. The new steps have not been tried on a phone yet.
2. When a PC is available, install the Windows build from GitHub Actions. Pair with one code, restart both, see that they connect, then remove one and see it refused. Then tag `m2`.
3. For Milestone 3: a computer paired by typed address is found again only through mDNS, so networks that block mDNS need its address remembered.

## Decisions

- Tauri is pinned to 2.x. The newest listing on crates.io is a 3.0 alpha, which we are not using.
- `/ping` still answers 200 while paused. Pause is remembered after a restart since Milestone 5.
- Copied URLs use the Mac's `.local` name. Shortcuts that contain an IP address still work until that address changes.
- `/push` limits the whole request body to 1,000,000 bytes, like the prototype. `/pull` returns 413 above that size.
- Start at Login is off until ticked. The app ID is `io.github.moazam-attiq.cliplilt`.
- New tokens are 48 hex characters, which avoids a base64 dependency. Existing tokens are kept.
- Build order is 1, 4, 2, 5, 3, 6, changed on 30 December 2026 because Milestone 5 needs no PC. Milestone numbers and tags stay the same.
- Setup uses two QR codes, so the one-time code never crosses the network over plain HTTP.
- `~/.cliplilt_token` is no longer used. Tokens are per phone and only their hash is stored, in `cliplilt.sqlite` in the app data folder. The root key is in the Keychain.
- The server certificate is made new at each start, so nothing has to renew it.
- TLS uses `aws-lc-rs`, because rustls has deprecated `ring`. The `time` crate sets certificate dates.
- Copy Send URL and Copy Receive URL left the menu, since the setup page shows the addresses.
- All windows are plain HTML, with no React and no build step.
- Pause covers everything. There is no pause for a single device.
- The certificate page must be opened in Safari. Chrome on the iPhone saved the certificate as a file and offered no install prompt (seen 29 December 2026).
- Ready-made Shortcut links moved to Milestone 6. Suggested, not yet agreed: Add buttons plus one copied value holding the address and token. Prefilled Shortcuts are not suggested, because signing them for anyone sends Apple a copy with the token.
- A pairing try counts when the exchange starts. The swapped details are authenticated, not encrypted. Milestone 2 is split into 2a and 2b.
- `hello` has no `counter` yet. It arrives with the sync rules in Milestone 3.
- The device table is now version 1: text IDs, and either a token hash or a certificate fingerprint.
- The Windows app has no iPhone setup and no Pause, since it does not read the clipboard until Milestone 3.
- History keeps `source` as a name, not a device ID, so it stays readable after a device is removed. The counter and SHA-256 belong to the sync messages in Milestone 3.
- Text already on the clipboard when the app starts is not saved.
- Computers are found with `mdns-sd`, which its authors call beta. Typing an IP address also works.
- CI pins Rust 1.100.1, so a new Rust release cannot break it. The discovery test is skipped there.

## Notes

- Tauri's command-line tool runs through `npx`, pinned to 2.13.1. The checks need the `rustfmt` and `clippy` components.

- The development Mac is an Intel Mac on macOS 13.7.8 with Rust 1.100.1. The blueprint's risk table calls it a macOS 12 Mac.
