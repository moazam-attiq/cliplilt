# ClipLilt

Copy text on one device and paste it on another, across Mac, Windows and iPhone. Your devices talk directly over your own Wi-Fi, with no cloud server and no shared Apple Account. See it in action on the [website](https://moazam-attiq.github.io/cliplilt/).

- **Mac and Windows:** copy on one, paste on the other. It happens by itself, usually within a second.
- **iPhone:** two Shortcuts, one to send your clipboard to the Mac and one to receive the Mac's.
- **History:** the last 200 clips on each computer, with search.

## Install

Download ClipLilt from the [latest release](https://github.com/moazam-attiq/cliplilt/releases/latest). The apps aren't signed with a paid certificate, so your computer warns you the first time you open one.

### Mac

You need macOS 13 or newer, on Intel or Apple Silicon.

1. Open the `.dmg` file and drag ClipLilt to Applications.
2. Open ClipLilt from Applications. macOS blocks it the first time.
3. Open **System Settings**, then **Privacy & Security**. Scroll down and click [**Open Anyway**](https://support.apple.com/en-us/102445).
4. If macOS asks about the local network, allow it. ClipLilt needs it to reach your other computers.

ClipLilt has no window or Dock icon. Look for its icon in the menu bar.

### Windows

You need 64-bit Windows 10 or newer.

1. Run the `.exe` file. If Windows warns you, choose **More info**, then **Run anyway**.
2. If Windows asks about network access, allow **private networks**.

If setup stays on **Installing WebView2**, your PC is missing a free Microsoft component and is downloading it, which can take several minutes. If it never ends, close setup, install the x64 **Evergreen Standalone Installer** from [Microsoft's WebView2 page](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) and run ClipLilt's setup again.

ClipLilt runs in the system tray, near the clock.

On either system, tick **Start at Login** in the menu to open ClipLilt by itself.

## Connect your devices

All your devices must be on the same Wi-Fi.

### Two computers

1. Choose **Pair a Computer…** on both.
2. On one, choose the other computer and type the 8-digit code it shows.

If a computer isn't listed, type its IP address instead. This works between any mix of Macs and Windows PCs. With three or more, pair each one with every other.

### iPhone

The iPhone connects to a Mac, and the Mac passes its text on to your other computers. The setup needs internet once, to add the Shortcuts.

1. On the Mac, choose **Set Up iPhone…**.
2. Scan the first QR code, open the page in Safari and follow its steps. They make the iPhone trust your Mac.
3. Scan the second QR code and tap **Copy**.
4. Tap **Add Send**, then **Add Receive**. Paste the copied value each time you are asked.

Copy something on the iPhone and run **ClipLilt Send**, or run **ClipLilt Receive** to get what's on the Mac. Allow the connection if the iPhone asks. For quick access, set them to **Back Tap** (Settings, Accessibility, Touch) or the Action button.

The [Shortcuts guide](shortcuts/README.md) shows what is inside them.

## Privacy and security

Everything you copy as text on one computer goes to every computer paired with it. **Pause** in the menu stops saving, sending and receiving on that computer until you turn it off.

**What ClipLilt protects**

- **Text on the network is encrypted.** Computers use TLS 1.3 and check each other's certificate. The iPhone uses HTTPS with a certificate your Mac creates.
- **Only paired devices get in.** A pairing code lasts 2 minutes or 3 tries and never crosses the network. Each iPhone has its own token, and the Mac stores only its hash.
- **Removing a device cuts it off.** You do this in **History and Devices…** or **Pair a Computer…**, and the others keep working.
- **The iPhone's trust is limited.** Your Mac's certificate can only vouch for `.local` names, never for a website or an IP address.
- **Hidden passwords are skipped.** ClipLilt ignores copies that password managers mark as private.

**What it does not protect**

- **Unmarked passwords.** One copied from an ordinary app or web page is synced and saved like any other text.
- **History on the disk.** It isn't encrypted, so anyone who can open your files can read it. Turn on FileVault or BitLocker, and use **Clear History** when you need to.
- **A lost or infected device.** It can read what you copy until you remove it.
- **Your computer's name.** Everyone on the same network can see it, and that ClipLilt is running. They can't connect without pairing.
- **The iPhone's token.** It is saved inside your two Shortcuts, which iCloud may sync to your other Apple devices. Never share those copies.

The pairing code relies on the [`spake2`](https://docs.rs/crate/spake2/latest) library, which has had no independent security audit. ClipLilt hasn't had one either.

## Limits

- Text only, up to 1 MB. Images and files are ignored.
- Same Wi-Fi only. Some office and guest networks stop devices from seeing each other.
- Copies made while a computer is off or out of reach are not sent later. Syncing continues with the next copy.
- The iPhone can't sync by itself, and it needs a Mac that is awake. A Windows PC alone can't connect to an iPhone.
- There is no Android or Linux version.
- There are no automatic updates. To update, quit ClipLilt and install the new version. The Mac may ask for its Keychain again.
- Tested by hand on one Intel Mac with macOS 13, one Apple Silicon Mac, one Windows PC and one iPhone.

## How it works

```mermaid
flowchart LR
  phone["iPhone<br/>two Shortcuts"] <-->|"HTTPS + token"| mac["Mac app<br/>Rust core"]
  mac <-->|"mutual TLS 1.3"| pc["Windows app<br/>same Rust core"]
  mac <--> macClip["Mac clipboard<br/>and history"]
  pc <--> pcClip["Windows clipboard<br/>and history"]
```

There is no central server. Each computer runs the whole app, and all the rules live in one Rust core that is tested with a fake clipboard. The app around it uses Tauri 2 and plain HTML.

- **The newest copy wins.** Every copy gets a number higher than any seen before. If two computers copy at the same moment, both pick the same winner.
- **No echoes.** A received clip changes the clipboard, which looks like a new copy. ClipLilt recognises its own change and doesn't send it back.
- **Nothing old comes back.** After a lost connection, computers reconnect by themselves but never replace your clipboard with something you missed.

**Why Shortcuts and not an iPhone app?** iOS doesn't let an app watch the clipboard in the background, so an app would still need a tap for every copy. Shortcuts need the same single tap, work from Back Tap or the Action button, and need no App Store or paid developer account.

The [blueprint](docs/BLUEPRINT.md) has the full design, API and sync rules, and the [progress notes](docs/PROGRESS.md) list the decisions made along the way.

## Build it yourself

You need Rust 1.97 or newer and Node.js. A Mac also needs Apple's Command Line Tools, and Windows needs the Visual Studio C++ Build Tools.

```bash
cd apps/desktop/src-tauri
npx @tauri-apps/cli@2.13.1 build
```

This makes a `.dmg` on a Mac or an installer on Windows, in `target/release/bundle`. To run the checks from the main folder:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Debug builds use their own ports and data, so they can run next to the installed app.

| Folder | What is in it |
| --- | --- |
| [`crates/core`](crates/core) | Pairing, sync rules, storage and the servers |
| [`crates/clipboard`](crates/clipboard) | Reading and writing the Mac and Windows clipboards |
| [`apps/desktop`](apps/desktop) | The menu, the tray and the windows |
| [`shortcuts`](shortcuts) | The script that makes both Shortcuts, and a guide |
| [`site`](site) | The website, in plain HTML, CSS and JavaScript |
| [`prototype`](prototype) | The first version, a small Python server. It no longer works with the current Shortcuts |

## Remove ClipLilt

1. Untick **Start at Login** and quit ClipLilt.
2. On a Mac, move ClipLilt to the Trash. On Windows, uninstall it from Settings.
3. To delete the history and paired devices too, delete the `io.github.moazam-attiq.cliplilt` folder. It is in `~/Library/Application Support` on a Mac and `%APPDATA%` on Windows.
4. To delete its private keys, search for `cliplilt` in Keychain Access on a Mac, or in Credential Manager under Windows Credentials on Windows, and delete what you find.
5. On the iPhone, delete both Shortcuts. Then remove **ClipLilt Root** in Settings, General, VPN & Device Management.

## Licence

[MIT](LICENSE). Each release also lists the licences of the libraries inside the apps.
