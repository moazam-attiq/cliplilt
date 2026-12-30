# Progress

Updated 30 December 2026.

## Current milestone

Milestone 2. Part 2a, the pairing code and its tests, is done. Part 2b, the Windows app and pairing screens, has not started.

## Done

- Milestone 0: the Python server and two Shortcuts move text both ways between iPhone and Mac (29 December 2026).
- Repo set up with the blueprint, the prototype and the project rules in `CLAUDE.md`.
- Milestone 1: after a restart, both Shortcuts work without opening Terminal (confirmed 29 December 2026, tag `m1`).
- Milestone 1 code: core server, Mac clipboard adapter and menu bar app. The built app returned the same status codes as the prototype for nine requests.
- Milestone 4: set up and checked on a real iPhone (confirmed 29 December 2026, tag `m4`).
- Milestone 4 code: certificates, phone tokens, HTTPS server, setup pages and setup window. macOS accepts the certificates.
- Milestone 2a: code pairing, trusted computers and the mutual TLS `/peer` connection, in `crates/core`. Tested between two devices on one Mac. The app does not use it yet, and nothing has run on Windows.

## Next

1. Plan 2b and agree it: the Windows tray app, pairing screens on both computers, finding devices by name with mDNS, and keeping each computer's key in the Keychain or Credential Manager.
2. In 2b, `Computer` and `Server` must share one device list. Port 8766 serves both iPhone setup and computer pairing, so only one can be open at a time.
3. Install the next build on the Mac. It upgrades the device table and should keep the paired iPhone. A test covers this, but check it on the real data.

## Decisions

- Tauri is pinned to 2.x. The newest listing on crates.io is a 3.0 alpha, which we are not using.
- `/ping` still answers 200 while paused. Pause resets when the app restarts.
- Copied URLs use the Mac's `.local` name. Shortcuts that contain an IP address still work until that address changes.
- `/push` limits the whole request body to 1,000,000 bytes, like the prototype. `/pull` returns 413 above that size.
- Start at Login is off until ticked. The app ID is `io.github.moazam-attiq.cliplilt`.
- New tokens are 48 hex characters, which avoids a base64 dependency. Existing tokens are kept.
- GitHub Actions waits until the first push.
- Build order is 1, 4, 2, 3, 5, 6. Milestone numbers and tags stay the same.
- Setup uses two QR codes, so the one-time code never crosses the network over plain HTTP.
- `~/.cliplilt_token` is no longer used. Tokens are per phone and only their hash is stored, in `cliplilt.sqlite` in the app data folder. The root key is in the Keychain.
- The server certificate is made new at each start, so nothing has to renew it.
- TLS uses `aws-lc-rs`, because rustls has deprecated `ring`. The `time` crate sets certificate dates.
- Copy Send URL and Copy Receive URL left the menu, since the setup page shows the addresses.
- The setup window is plain HTML. React waits for the history screen.
- Removing a phone waits for Milestone 5.
- The certificate page must be opened in Safari. Chrome on the iPhone saved the certificate as a file and offered no install prompt (seen 29 December 2026).
- Ready-made Shortcut links moved to Milestone 6. Suggested, not yet agreed: Add buttons plus one copied value holding the address and token. Prefilled Shortcuts are not suggested, because signing them for anyone sends Apple a copy with the token.
- A pairing try counts when the exchange starts. The swapped details are authenticated, not encrypted. Milestone 2 is split into 2a and 2b.
- `hello` has no `counter` yet. It arrives with the sync rules in Milestone 3.
- The device table is now version 1: text IDs, and either a token hash or a certificate fingerprint. `paused` and `last_seen` wait until something uses them.

## Notes

- Tauri's command-line tool runs through `npx`, pinned to 2.13.1. The checks need the `rustfmt` and `clippy` components.

- The development Mac is an Intel Mac on macOS 13.7.8 with Rust 1.100.1. The blueprint's risk table calls it a macOS 12 Mac.
