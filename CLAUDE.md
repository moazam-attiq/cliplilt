# ClipLilt

Personal project and portfolio piece: syncs clipboard text between Macs, Windows PCs and an iPhone. Android, pictures and videos come later.

Read first, in full:

- `docs/BLUEPRINT.md`: the agreed design. It decides scope, API, sync rules, security and milestones.
- `docs/PROGRESS.md`: current milestone, what is done, what is next, decisions.
- `prototype/cliplilt_server.py`: the working Python server that the two iPhone Shortcuts, Send and Receive, were built against.

## Where the work goes

- Everything lives in this directory, as one git repo: Rust crates, desktop app, Shortcuts notes, docs and CI. No second repo, submodule or sibling folder.
- Before changing anything, check that `git rev-parse --show-toplevel` is this directory. If it isn't, stop and say so.
- Follow the repo layout in the blueprint, with one Cargo workspace at the root.
- Runtime data stays outside the repo: `~/.cliplilt_token` and the system app data folder.
- Never print, log or commit a token, private key or clipboard text.

## Git

- Work on `main` in small commits, each one building and passing its tests.
- This is a personal project under the GitHub account `moazam-attiq`. Before the first commit, show the `user.name` and `user.email` git would use and wait for an OK. Change them with `git config --local` only.
- Do not create a GitHub repo, add a remote, push or publish a release unless asked.
- Tag a milestone (`m1`, `m2` and so on) only after its "Done when" check is confirmed by the user.

## How to work

- One milestone at a time, in the blueprint's build order: 1, 4, 2, 5, 3, 6, 7, 9, 8, then 10 to 13. Stop at the end of each one and wait to be told to start the next.
- Start each milestone with a short plan: files, dependencies with a reason for each, and anything unclear. Wait for an OK, then build it.
- Keep it simple. Direct code, no abstractions for features that don't exist yet. The one planned interface is the clipboard, so tests can use a fake one.
- If the blueprint is wrong or blocks the work, say so and suggest a fix. Once agreed, update the blueprint in the same commit as the code.
- Check the current docs for Tauri 2 and each crate instead of relying on memory. Tauri 2.13.1 and Rust 1.97 or newer are known to work on this Mac.
- If `cargo` isn't found, run `export PATH="$HOME/.cargo/bin:$PATH"`.
- Never say something works unless you ran it. The iPhone, login startup and the Windows PC cannot be tested from here: give short numbered steps and wait for the results.
- Update `docs/PROGRESS.md` at the end of every session.
- Keep replies short and in English.

Before each commit:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
