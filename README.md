# OSSI Optimizer

A one-click optimizer for Windows 11. It scans the PC, builds two plans and applies the one you pick:

- **Optimized:** changes with no cost to security, features or stability.
- **All in:** every applicable change, including ones that cost security, features, power or heat, with the price shown before you confirm. Windows Update is never blocked.

Every change is recorded before it is made, read back after it is made, and can be undone. Changes that cannot be undone are marked before you confirm.

> **Status:** early development. There is no release yet, and the app does not change anything on your PC yet.

## Requirements

- Windows 11 24H2 (build 26100) or newer, x64.
- Administrator rights. The app asks for them through UAC when it starts.

## Network

The app only calls the network from its Rust core, never from the UI. A guest only checks for updates. The full list, once implemented:

| Where | When |
|---|---|
| `github.com/Oscar0912351/optimizer` releases and GitHub's file servers | Update check 15 seconds after start, then once an hour. A new version downloads and verifies itself in the background; it is only installed when you choose Restart to update |
| `ossidev.dk` | Only if you choose to sign in with OSSI. A password you type in the app goes there and nowhere else; it is never stored or logged |
| `lh3.googleusercontent.com`, `avatars.githubusercontent.com`, `cdn.discordapp.com`, `media.discordapp.net` | Only when signed in and your OSSI account has a picture from Google, GitHub or Discord: the app fetches that picture to show it |

No analytics, no crash upload, no telemetry.

## Building

Needs Rust 1.95+, Node 24 and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for Windows.

```powershell
npm install
npm run dev:app      # tauri dev in an elevated window (one UAC prompt)
cargo run -p ossi-opt -- --help   # the engine without a UI
```

Checks:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
npm run typecheck
npm run lint
npm run build
```

## Layout

| Path | What |
|---|---|
| `crates/engine` | System engine: scan, catalogue, plans, apply, verify, undo, measure. No UI, no network |
| `crates/cli` | `ossi-opt`, the engine from the command line (JSON out) |
| `src-tauri` | Desktop shell: window, IPC, account, updates |
| `src` | React UI. Types for IPC are generated from Rust (`npm run bindings`) |

## License

MIT. See [LICENSE](LICENSE).
