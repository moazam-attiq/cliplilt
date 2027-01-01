# ClipLilt blueprint

29 December 2026

ClipLilt copies text on one device and pastes it on another, across Mac, Windows and iPhone, with no shared Apple Account. It is for personal use and a portfolio, so version 1 stays small: one desktop app for Mac and Windows, plus two iPhone Shortcuts.

## Scope of version 1

| Area | In version 1 | Left out |
| --- | --- | --- |
| Content | Plain text up to 1 MB | Images, files, rich text |
| Mac and Windows | Menu bar or tray app, automatic sync both ways | Linux |
| iPhone and iPad | Send and Receive Shortcuts on Back Tap or the Action button | Native app |
| Network | Same Wi-Fi, works without internet | Remote relay, cloud account |
| Devices | Pair and unpair each device, pause everything | Multiple users |
| History | Last 200 clips, searchable, can be cleared | Syncing old history to a new device |

Two parts of the original idea are cut on purpose. A React Native app cannot read the clipboard in the background either, so it would add a native iOS build for little gain. A NestJS relay only matters away from home Wi-Fi.

### After version 1

Agreed on 1 January 2027. The table above describes version 1. These parts of it change, in milestones 7 to 13:

- A switch for each device, next to the Pause for everything.
- The iPhone can connect to a Windows PC too. Each pair of Shortcuts belongs to one computer.
- An Android app. Android lets no app read the clipboard in the background, so sending needs a tap there.
- Pictures, then videos, after everything else.
- One window with a new design, in place of three.
- A website on GitHub Pages, in this repo.

Still left out: Linux, a remote relay or cloud account, multiple users, and a native iPhone app.

## Architecture

There is no central server. Each computer runs the full app, and the iPhone talks to one home computer, which passes clips on to the others. The diagram shows a Mac as the home computer. Since milestone 10 it can be a Windows PC too.

```mermaid
flowchart LR
  subgraph mac["Mac app (home computer)"]
    macUI["Menu bar<br/>Tauri + HTML"] <--> macCore["cliplilt-core (Rust)<br/>pairing, sync rules, history<br/>HTTPS server for the iPhone"]
    macClip["Clipboard<br/>polls for change"] <--> macCore
  end
  subgraph win["Windows app"]
    winCore["cliplilt-core (Rust)<br/>same code as the Mac"] <--> winUI["System tray<br/>Tauri + HTML"]
    winCore <--> winClip["Clipboard<br/>polls for change"]
  end
  phone["iPhone Shortcuts<br/>Send: POST /push<br/>Receive: GET /pull"] <-->|HTTPS + device token| macCore
  macCore <-->|clips over mutual TLS| winCore
```

All logic lives in the Rust core, so it can be tested without a screen or a real clipboard. The home computer is the one that linked the iPhone. If it is asleep, the iPhone cannot send or receive.

| Part | Choice | Why |
| --- | --- | --- |
| Desktop shell | Tauri 2 | One codebase for Mac and Windows, with a Rust back end |
| Interface | Plain HTML, CSS and JavaScript | One small window needs no framework or build step |
| Networking | tokio, axum, rustls | One server handles Shortcuts and computer-to-computer sync |
| Discovery | mDNS (Bonjour), then a direct search of nearby addresses | Devices are recognised by their key, so a changed IP address breaks nothing, even where mDNS is blocked |
| History | SQLite | One local file, no setup |

Toolchain: Rust 1.97 or newer and Tauri 2.13.1, which built and ran on the development Mac on 29 December 2026.

The Mac app needs macOS 13 or newer and comes as one disk image for Intel and Apple Silicon. macOS 15 and newer ask before an app uses the local network, so the app says why it needs it.

## Pairing and security

Every device is paired once and gets its own credential, so removing one never affects the others.

### Computer to computer

1. Device A shows an 8-digit code that expires after 2 minutes or 3 tries. A try counts as soon as the exchange starts, so leaving early does not give a free guess. Someone on the same Wi-Fi can use up a code, and then you need a new one.
2. You choose A on device B, or type its IP address, and enter the code. Both sides run SPAKE2, a protocol [designed for this kind of code pairing](https://docs.rs/crate/spake2/latest), so the code never crosses the network.
3. They swap names and certificate fingerprints, each protected against changes by an HMAC made from the SPAKE2 key, and save each other as trusted. These details are not secret, so they are not encrypted.
4. Every later connection is mutual TLS 1.3 and is refused unless the fingerprint matches. Sessions are never resumed, so an unpaired device cannot slip back in.

### iPhone

1. The computer shows two QR codes, one step at a time. The setup pages exist only while that screen is open, for 10 minutes at most.
2. The first code opens a page over plain HTTP, so it offers only ClipLilt’s root certificate. Install it, compare its fingerprint with the one on the computer, then turn it on in [Certificate Trust Settings](https://developer.apple.com/library/content/qa/qa1948/_index.html).
3. The second code opens a page over HTTPS, which proves the certificate works. It gives one value to copy, which holds the computer’s address and this iPhone’s token. Its one-time code is only in the QR code, so it never crosses the network unencrypted.
4. The page has buttons that add ready-made Shortcuts, and an [import question](https://support.apple.com/guide/shortcuts/apdf330fd3a0/ios) in each asks for the copied value. The separate values are there too, for building them by hand. Downloading them needs internet once. The token is never saved in a shared Shortcut, because Apple receives a copy.

The Shortcuts then use the computer’s `.local` name with port 8765, so a changed IP address no longer breaks them. A Mac uses its own name. Windows may not answer to one, so a PC uses `cliplilt-<start of its device ID>.local`, which ClipLilt announces itself. The iPhone finds it only while ClipLilt is open and the firewall lets it answer.

### Rules

- Tokens are random, one per phone, sent in the `Authorization` header. The server stores only a hash.
- Private keys that are kept live in the macOS Keychain and Windows Credential Manager. The server’s key exists only in memory.
- The iPhone server hangs up on anyone who sends no complete request within 5 seconds, so strangers cannot use up its connections.
- The root certificate is limited to `.local` names and rules out all IP addresses, because a stolen key would otherwise let someone impersonate any site to the iPhone.
- Clip text never appears in logs.

### Certificate settings

An iPhone Shortcut accepted these settings on 29 December 2026.

- **Keys:** P-256 for both certificates.
- **Root:** `CA:TRUE, pathlen:0`, with a critical name constraint that permits only `local`. Since 31 December 2026 it also excludes every IPv4 and IPv6 address. A real iPhone accepts it.
- **Server:** the computer’s `.local` name as the subject alternative name, with `serverAuth` usage.

The tested certificates lasted 30 days. The app issues itself a new 1-year server certificate each time it starts, under a root that lasts 10 years.

## Sync rules

The newest copy wins, and a device never overwrites a clipboard with something old.

| Case | Rule |
| --- | --- |
| Two copies at nearly the same time | Each clip carries a counter that rises with every copy seen. The higher counter wins, and device ID breaks a tie. |
| Echo loop | After writing a received clip, the app ignores the clipboard change it caused: the same text within 2 seconds is not a new copy. |
| Device was offline | On reconnect, missed clips are not written to the clipboard or fetched. Sync resumes with the next copy. |
| Password managers on Mac | Clips marked `org.nspasteboard.ConcealedType` are never read, stored or sent. |
| Password managers on Windows | Clips that ask to be left alone through [Microsoft’s clipboard formats](https://learn.microsoft.com/en-in/windows/win32/dataxchg/clipboard-formats) are skipped too. |
| Sync is paused | Nothing is read, sent or accepted on that device, and history saves nothing. Pause is remembered after a restart. |
| Text over 1 MB, or not text | Ignored without a message. |
| One device is turned off | Each side has its own switch for the other, and clips pass only while both are on. Other devices are not affected. An iPhone that is turned off gets a 403. |
| A copy this device did not get | Connected computers also tell each other the highest counter, never the text. Otherwise the next copy here would look old to computers that did get it. |
| A device was removed | Its open connection ends, and it is refused from then on. |
| Three or more computers | Each pair is paired directly. A computer sends only its own copies and does not pass on others. |

macOS has no clipboard change event, so the app checks the pasteboard’s change count every 250 ms and reads the text only when it moves. Windows does the same with its clipboard sequence number, so both systems share one tested code path. In a rapid burst some copies in between may be skipped, but the last one always arrives.

## API, data and repo

The iPhone API keeps the prototype’s request and response shapes. Only the address and the place of the token change.

| Endpoint | Port | Used by | Purpose |
| --- | --- | --- | --- |
| `POST /push` | 8765, HTTPS | iPhone | Takes `{"text": "…"}`, writes it to this computer’s clipboard and syncs it to the others |
| `GET /pull` | 8765, HTTPS | iPhone | Returns this computer’s current clipboard as `{"ok": true, "text": "…"}` |
| `GET /ping` | 8765, HTTPS | iPhone | Checks the connection |
| `GET /setup/<one-time code>` | 8765, HTTPS | iPhone | Shows the token and addresses while pairing |
| `GET /setup` and `/setup/root.cer` | 8766, HTTP | iPhone | Offers the root certificate while pairing |
| `/pair` (WebSocket) | 8766, HTTP | Computers | SPAKE2 exchange while pairing |
| `/peer` (WebSocket) | 8767, mutual TLS | Computers | Live clip exchange |

Port 8766 is closed except while a linking screen is open. iPhone setup and computer pairing share it, so opening one ends the other. Leaving the screen or closing the window ends both.

Errors return `{"ok": false, "error": "…"}`:

| Status | Meaning |
| --- | --- |
| 400 | Body is not valid JSON, or `text` is missing or empty |
| 401 | Unknown or removed device |
| 403 | This iPhone is turned off on the computer. `/ping` still answers 200 |
| 404 | The clipboard has no text, or is marked as a password |
| 405 | Method is not GET or POST |
| 411 | `Content-Length` is missing on a push |
| 413 | Text is over 1 MB. For a push, the limit covers the whole request body |
| 500 | The system refused a clipboard read or write |
| 503 | Sync is paused. `/ping` still answers 200 |

Before milestone 4, the iPhone endpoints used HTTP with the token in the path, such as `/<token>/push`. That address no longer works.

### Messages between computers

Messages are JSON. A device that speaks another protocol version is refused with a clear error.

```json
{"type": "hello", "protocol": 2, "device_id": "…", "name": "…", "counter": 41, "on": true}
{"type": "clip", "counter": 42, "text": "…"}
```

The connection already proves who sent a clip and that nothing changed on the way, so a clip needs no origin, ID or checksum. Both sides ping every 3 seconds and hang up after 10 seconds of silence. Each ping carries the highest counter as 8 bytes. `on` is the sender’s switch for the other computer. Changing a switch ends the connection, and the next `hello` tells the new state. Version 0.1.0 has no `on` and sends empty pings, and still works with newer versions.

### Finding each other again

Pairing trusts a key, not an address, so it survives any change of network. While a paired computer is missing, the app tries these every 3 seconds:

1. The address from discovery.
2. The last address that worked.

If both fail, it tries port 8767 on the closest 254 addresses of each private network it is on. That takes about 3 seconds. It happens right after a connection is lost or the network changes, then every 20 seconds, and every 2 minutes once it has been on the same network for 5 minutes. A computer that is switched off here is not searched for. This works even when the firewall on one side blocks incoming connections and mDNS, because that side can still connect outwards. Strangers who answer learn nothing, because the certificate check fails before this computer shows its own.

It cannot help when the network keeps devices apart, or when both firewalls block incoming connections.

### Tables

| Table | Columns |
| --- | --- |
| `devices` | id, name, kind, cert_fingerprint, token_hash, paired_at, address, enabled |
| `clips` | id, source, text, copied_at. Repeated text is kept once, as the newest |
| `settings` | key, value: this device’s ID, the highest counter seen, whether sync is paused |

History is stored unencrypted in the user’s app data folder in version 1, so it relies on FileVault or BitLocker. Clearing it also overwrites the text in the file. A password copied from an app that does not mark it as concealed is saved like any other text.

### Repo layout

```text
cliplilt/
  crates/core/        sync rules, pairing, storage, server
  crates/clipboard/   Mac and Windows clipboard adapters
  apps/desktop/       Tauri shell and its window
  shortcuts/          the script that makes Send and Receive, and a guide
  site/               the website, published by GitHub Actions
  prototype/          the Python server that proved the idea
  docs/               protocol notes and diagram
```

## Milestones

Each milestone ends with something usable, so the project can stop at any point and still work. The build order is 1, 4, 2, 5, 3, 6. Milestone 4 comes early because it replaces plain HTTP, and milestone 5 comes before 3 because it needs no Windows PC. Windows gets history and Pause with milestone 3, when it starts reading its clipboard. Milestone 2 has two parts: 2a is the pairing code and its tests, and 2b is the Windows app and the pairing screens. `m2` is tagged after 2b. Then come 7, 9, 8 and 10 to 13. Milestone 9 comes before 8 so that the website can use the same look.

| # | Build | Done when |
| --- | --- | --- |
| 0 | Python server and two Shortcuts | Text moves both ways between iPhone and Mac. **Done 29 Dec 2026.** |
| 1 | Mac menu bar app in Tauri, replacing the Python server | After a restart, both Shortcuts work without opening Terminal. **Done 29 Dec 2026.** |
| 2 | Windows tray app and computer pairing | Mac and Windows trust each other after one code, and an unpaired device is refused. **Done 30 Dec 2026.** |
| 3 | Automatic sync between Mac and Windows | Copy on one, paste on the other within 1 second, with no echo loop in 100 rapid copies. **Done 30 Dec 2026.** |
| 4 | iPhone QR setup, HTTPS and per-device tokens | An iPhone gets its certificate, address and token from the QR codes, both Shortcuts work over HTTPS, and plain HTTP is switched off. **Done 29 Dec 2026.** |
| 5 | History, pause and unpair screens | Search finds a clip, and an unpaired iPhone gets a 401. **Done on the Mac 30 Dec 2026.** |
| 6 | Release, ready-made Shortcut links and portfolio page | A stranger can understand it from the README, install it from GitHub Releases and add both Shortcuts from the setup page. **Done 31 Dec 2026.** |
| 7 | Reliable reconnecting and a switch for each device | A paired Mac and PC move to another network and sync again within 30 seconds without pairing. With three computers, turning one off leaves the other two syncing |
| 8 | Website on GitHub Pages | A visitor sees what ClipLilt does, why it was needed and how it works, and can reach the downloads. **Done 1 Jan 2027.** |
| 9 | New app design for Windows and Mac | One window holds devices, history and linking, with the two QR codes as clear steps. Checked on a real Mac and PC |
| 10 | iPhone to Windows | Send and Receive work with a PC and no Mac |
| 11 | Android app | Text moves both ways with Windows and Mac |
| 12 | Pictures | They copy between all devices |
| 13 | Videos | Large files arrive whole without slowing down text |

Milestone 1 still uses plain HTTP and the URL token, so keep it on trusted Wi-Fi until milestone 4.

### Milestone 1 in detail

- **Server:** the same three endpoints, port and token file (`~/.cliplilt_token`) as the prototype, so both Shortcuts work unchanged.
- **Menu:** running status, Pause, Copy Send URL, Copy Receive URL, Start at Login, Quit. Pause resets when the app restarts, until milestone 5. Copied URLs use the Mac’s `.local` name.
- **Startup:** opens at login once Start at Login is ticked, with no Dock icon and no window.
- **Clear failure:** if port 8765 is taken, the menu says so.
- **Not included:** Windows, pairing, encryption, history and other windows.

### Testing

The core is tested with a fake clipboard, so sync rules, limits and errors run on any machine. Real clipboards, Shortcuts, login startup and pairing are checked by hand at the end of each milestone. GitHub Actions runs formatting, lint and tests on Mac and Windows. A version tag also builds both downloads and puts them in a draft release, which is published by hand.

## Risks to test early

The first two could have changed the design. Both passed on 29 December 2026, so the plan stands.

| Risk | Quick test | If it fails |
| --- | --- | --- |
| Shortcuts may reject the private certificate or a `.local` address | Serve `/ping` over HTTPS with a test root certificate and call it from a Shortcut. Passed 29 Dec 2026. | Keep HTTP with tokens on trusted Wi-Fi, and say so in the README |
| The macOS 13 Mac may struggle to build Tauri. Apps support [macOS 10.13 and later](https://v2.tauri.app/fr/distribute/macos-application-bundle/), but build tools move faster | Build an empty tray app on it. Passed 29 Dec 2026. | Build Mac releases in GitHub Actions |
| Newer macOS versions may ask before an app reads the clipboard. This was [announced in 2025 but reported off by default in macOS 26](https://mjtsai.com/blog/2025/05/12/pasteboard-privacy-preview-in-macos-15-4) | Try it on a Mac with the newest macOS | Add a setup step that asks the user to allow access |
| The `spake2` library [has had no independent audit](https://docs.rs/crate/spake2/latest) | None needed for personal use | State it plainly in the README |
| Office or guest Wi-Fi may block devices from seeing each other | Run the prototype on that network | Allow a typed address, or use a phone hotspot |
| Unsigned builds trigger warnings on Mac and Windows | Install a build on a clean machine | Explain it in the README, since signing costs money |

## Portfolio presentation

The strongest story is the engineering: a peer-to-peer protocol with its own pairing, encryption and conflict rules, built around a real iOS limit.

- [ ] A 30-second video: copy on the iPhone, paste on Windows, copy on the Mac, paste on the iPhone
- [x] README with the diagram, a threat model and known limits
- [x] Tests for the sync rules, including echo loops and simultaneous copies
- [x] GitHub Actions that build and test on Mac and Windows
- [x] A short write-up on why the iPhone uses Shortcuts instead of an app
