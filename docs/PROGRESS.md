# Progress

Updated 29 December 2026.

## Current milestone

Milestone 1: Mac menu bar app. Built and tested on the Mac. Waiting for the restart check with both Shortcuts.

## Done

- Milestone 0: the Python server and two Shortcuts move text both ways between iPhone and Mac (29 December 2026).
- Repo set up with the blueprint, the prototype and the project rules in `CLAUDE.md`.
- Milestone 1 code: core server, Mac clipboard adapter and menu bar app. The built app returned the same status codes as the prototype for nine requests. No push to the real clipboard, menu click, login startup or iPhone has been tested yet.

## Next

1. Install the app, restart the Mac and check that both Shortcuts work.
2. Once confirmed, tag `m1` and plan Milestone 2.

## Decisions

- Tauri is pinned to 2.x. The newest listing on crates.io is a 3.0 alpha, which we are not using.
- `/ping` still answers 200 while paused. Pause resets when the app restarts.
- Copied URLs use the Mac's `.local` name. Shortcuts that contain an IP address still work until that address changes.
- `/push` limits the whole request body to 1,000,000 bytes, like the prototype. `/pull` returns 413 above that size.
- Start at Login is off until ticked. The app ID is `io.github.moazam-attiq.cliplilt`.
- New tokens are 48 hex characters, which avoids a base64 dependency. Existing tokens are kept.
- GitHub Actions waits until the first push.

## Notes

- Tauri's command-line tool runs through `npx`, pinned to 2.13.1. The checks need the `rustfmt` and `clippy` components.

- The development Mac is an Intel Mac on macOS 13.7.8 with Rust 1.100.1. The blueprint's risk table calls it a macOS 12 Mac.
