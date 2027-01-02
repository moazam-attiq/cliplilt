# Progress

Updated 2 January 2027.

## Current milestone

Milestone 10: iPhone to Windows. The plan was approved on 1 January 2027 and the code is done. A debug copy on the development Mac, made to behave like a PC, answered over the PC’s `.local` name: the certificate page opened, and a client that trusted the certificate got in. GitHub Actions built it for Windows, but on 2 January 2027 the installer stayed on "Installing WebView2" on the real PC, which seems to be missing that Microsoft component. It ran hidden, so nobody could see whether it was still downloading. The installer now shows Microsoft's own window and writes `%TEMP%\ClipLilt-setup.log`.

Still open from before, Milestone 9: the new app design. The design and plan were approved on 1 January 2027. The code is done. In a debug run on the development Mac, each screen opened and closed the setup port as it should. On 2 January 2027 it passed the test steps on real Macs. The PC is still to be tested.

Still open from before, Milestone 7: reliable reconnecting and a switch for each device. The plan was approved on 1 January 2027. The code is done and tested with simulated devices. On 2 January 2027 it passed the test steps between two Macs, and between a Mac and an iPhone. `m7` waits for the same test between a Mac and a PC.

Milestones 0 to 6 and 8 are done and version 0.1.0 is public.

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
- Both Shortcuts show the Mac's error messages (checked on a real iPhone with Pause, 30 December 2026). A removed iPhone had been refused silently.
- Milestone 2: a real Mac and Windows PC pair with one code, reconnect after a restart, and stop syncing once one is removed (confirmed 30 December 2026, tag `m2`).
- Milestone 3: copies arrive within a second between a real Mac and Windows PC, and 100 rapid copies on the Mac left both on the last one, with no echo (confirmed 30 December 2026, tag `m3`).
- Milestone 3 code: sync rules in `sync.rs`, lasting connections, the Windows clipboard, and history and Pause on Windows.
- Safety check (31 December 2026): Claude read all the network, pairing and storage code. Two problems were found, fixed and tested: strangers could hold connections to the iPhone port open, and the root certificate did not rule out IP addresses. `cargo-audit` found no known vulnerabilities. Its three "unmaintained" notices are for Linux libraries that are in neither app.
- Draft release `v0.1.0`, built by GitHub Actions, tested from its downloads (confirmed 31 December 2026): on an Intel and an Apple Silicon Mac, on the Windows PC, and on the iPhone with a new root certificate.
- Version 0.1.0 is public (31 December 2026). Without signing in, the page, the README links and the downloads work, and the files are the ones tested as a draft.
- Both ready-made Shortcuts were added from the setup page on a real iPhone, and sending, receiving and the Pause message worked (confirmed 30 December 2026). The iCloud links hold no address or token.
- Milestone 6: someone new installed ClipLilt and added both Shortcuts using only the README (confirmed 31 December 2026, tag `m6`).
- Milestone 7 code: a direct search for paired computers when mDNS is blocked (3.2 seconds for a home network), a switch for each device with its state shown on both sides, and a shared copy count so that turning one pair off does not disturb the others.
- Milestone 9 code: one window for devices, history and linking replaces three. The menu opens its screens, and Pause is in the window too. Leaving a linking screen ends its code at once.
- Milestone 8: the website is live at <https://moazam-attiq.github.io/cliplilt/> (confirmed 1 January 2027, tag `m8`). Without signing in, the page, the animation and every link work.
- Milestone 10 code: the iPhone server, menu item and linking screen now work on Windows too. macOS’s own lookup finds the name a PC announces.
- Milestone 5 code: history, the History and Devices window, and a Pause that is remembered.

## Next

0. Get the test version installed on the PC.
1. Test Milestone 7 on a real Mac and PC: change networks, then turn devices off and on. Windows needs a build from GitHub Actions. Then tag `m7`.
2. Try the new window on a real Mac and PC, in the same sitting as the Milestone 7 tests. Then tag `m9`.
3. When the next version is released, add the switches, the Windows Firewall advice, the new menu names and iPhone to Windows to `README.md`, `shortcuts/README.md` and the website. All three still describe 0.1.0.
4. Test Milestone 10 with a real iPhone and PC while the Mac is off, in the same sitting. Then tag `m10`.
5. Plan Milestone 11, the Android app.

## Decisions

- The Windows installer downloads WebView2 when a PC lacks it. Including it would add about 127 MB to a 5 MB file.
- Tauri is pinned to 2.x. The newest listing on crates.io is a 3.0 alpha, which we are not using.
- `/ping` still answers 200 while paused. Pause is remembered after a restart since Milestone 5.
- Copied URLs use the Mac's `.local` name. Shortcuts that contain an IP address still work until that address changes.
- `/push` limits the whole request body to 1,000,000 bytes, like the prototype. `/pull` returns 413 above that size.
- Every push to `main` that changes `site/` publishes the website through `pages.yml`.
- The website has no libraries, outside fonts, cookies or tracking, and describes only what the public version does. Both download buttons open the latest release, because the file names contain the version.
- The README was the portfolio page for version 0.1.0. A website on GitHub Pages is Milestone 8. Vercel would need another account and its extras are not needed for a static page.
- The Mac download is one disk image for Intel and Apple Silicon. It needs macOS 13, the oldest version tested.
- A tag such as `v0.1.0` starts `release.yml`. It must match the version in `Cargo.toml`. The result is always a draft, published by hand. Each release includes the licences of the libraries used, listed by `cargo-about`.
- Start at Login is off until ticked. The app ID is `io.github.moazam-attiq.cliplilt`.
- New tokens are 48 hex characters, which avoids a base64 dependency. Existing tokens are kept.
- Build order is 1, 4, 2, 5, 3, 6, changed on 30 December 2026 because Milestone 5 needs no PC. Milestone numbers and tags stay the same.
- Setup uses two QR codes, so the one-time code never crosses the network over plain HTTP.
- `~/.cliplilt_token` is no longer used. Tokens are per phone and only their hash is stored, in `cliplilt.sqlite` in the app data folder. The root key is in the Keychain.
- The server certificate is made new at each start, so nothing has to renew it.
- TLS uses `aws-lc-rs`, because rustls has deprecated `ring`. The `time` crate sets certificate dates.
- Copy Send URL and Copy Receive URL left the menu, since the setup page shows the addresses.
- The window is plain HTML, with no React and no build step. Its look is a clipboard: a sheet of paper under the icon's blue clip, with everything else in quiet greys.
- The app says "link" where the code and the blueprint say "pair".
- New copies made on a Mac are saved as "This Mac". Older ones still say "Mac".
- Pause covers everything. Since Milestone 7 each device also has its own switch.
- The certificate page must be opened in Safari. Chrome on the iPhone saved the certificate as a file and offered no install prompt (seen 29 December 2026).
- The ready-made Shortcuts ask for one value holding the address and token. They are not prefilled, because signing them for anyone sends Apple a copy with the token. `shortcuts/build.py` makes them.
- A pairing try counts when the exchange starts. The swapped details are authenticated, not encrypted. Milestone 2 is split into 2a and 2b.
- Computers speak protocol 2 since Milestone 3. Older builds are refused with a clear message.
- The device table is now version 1: text IDs, and either a token hash or a certificate fingerprint.
- The Windows app has no iPhone setup. The Mac is the home computer.
- `clipboard-win` handles the Windows clipboard. A paired computer's last address is saved, for networks that block mDNS.
- History keeps `source` as a name, not a device ID, so it stays readable after a device is removed.
- Text already on the clipboard when the app starts is not saved.
- Computers are found with `mdns-sd`, which its authors call beta. Typing an IP address also works.
- CI pins Rust 1.100.1, so a new Rust release cannot break it. The discovery test is skipped there.

## Notes

- Tauri's command-line tool runs through `npx`, pinned to 2.13.1. The checks need the `rustfmt` and `clippy` components.

- The development Mac is an Intel Mac on macOS 13.7.8 with Rust 1.100.1. The blueprint's risk table calls it a macOS 12 Mac.
