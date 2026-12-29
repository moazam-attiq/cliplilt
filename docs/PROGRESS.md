# Progress

Updated 29 December 2026.

## Current milestone

Milestone 4: iPhone QR setup, HTTPS and per-phone tokens. Built and tested on the Mac. Waiting for the check on a real iPhone.

## Done

- Milestone 0: the Python server and two Shortcuts move text both ways between iPhone and Mac (29 December 2026).
- Repo set up with the blueprint, the prototype and the project rules in `CLAUDE.md`.
- Milestone 1: after a restart, both Shortcuts work without opening Terminal (confirmed 29 December 2026, tag `m1`).
- Milestone 1 code: core server, Mac clipboard adapter and menu bar app. The built app returned the same status codes as the prototype for nine requests.
- Milestone 4 code: certificates, phone tokens, HTTPS server, setup pages and setup window. macOS accepts the certificates. No iPhone has used it yet.

## Next

1. Set up the iPhone with the two QR codes and check both Shortcuts.
2. Add iCloud links for the Shortcuts to the setup page, then tag `m4`.
3. Return to Milestone 2. A plan for its first half, pairing code only, was drafted but not approved. It suggests counting a pairing try when the exchange starts, authenticating rather than encrypting the swapped details, and splitting the milestone into 2a (pairing) and 2b (apps).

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

## Notes

- Tauri's command-line tool runs through `npx`, pinned to 2.13.1. The checks need the `rustfmt` and `clippy` components.

- The development Mac is an Intel Mac on macOS 13.7.8 with Rust 1.100.1. The blueprint's risk table calls it a macOS 12 Mac.
