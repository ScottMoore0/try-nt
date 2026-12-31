# Try NT

> **Independent Community Project:** Try NT is an independent, open-source Windows 11 desktop launcher for evaluating **unmodified official [LiberNT](https://github.com/LiberNT/LiberNT) releases** using bundled QEMU + Windows Hypervisor Platform (WHPX). Try NT is not affiliated with or endorsed by the LiberNT Project or Microsoft Corporation. LiberNT trademarks and artwork belong to the LiberNT Project; Windows is a trademark of Microsoft Corporation.

## What It Does
Download `TryNT-windows-x86_64.zip`, extract, double-click **`TryNT.exe`**, and boot an official LiberNT `amd64` build in a single native Windows 11 window — no manual QEMU commands, no admin rights required once WHPX is enabled, and zero modifications to upstream LiberNT disk images.

### Features
- **100% Native Rust + Win32:** ~3 MB executable using Common Controls v6 & DWM dark/light titlebar sync — zero Electron, zero WebView2, zero `egui`, zero telemetry.
- **Modern UEFI-First NT 10 Defaults:** OVMF UEFI, WHPX hardware acceleration, safe named CPU fallback ladder (never `-cpu host`/`max` under WHPX), `3072 MiB` safe DMA RAM ceiling, NVMe (`stornvme.sys`), and `-device bochs-display,edid=on` (ready for LiberNT's WDDM `qemuvga.sys`).
- **Single-Window Windows 11 Experience:** Flicker-free Boot Curtain (`SetWindowRgn` + `WS_EX_TOOLWINDOW`), `SetWinEventHook` title/branding enforcement, `WH_MOUSE_LL` + `Alt+F4` + `WM_QUERYENDSESSION` graceful close-guard, system tray menu, and `<100 ms` QCOW2 Factory Reset.
- **Optional Guest Integration (`trynt-guest.exe`):** Mounts a read-only USB Guest Tools drive (`START-GUEST-AGENT.bat`) inside unmodified LiberNT for optional bidirectional text + PNG clipboard (with password-manager privacy filtering), bidirectional Shared Folder sync (`Shared/` ↔ `C:\Users\Public\HostShared`), `ChangeDisplaySettingsExW` resize, and `shutdown /s /t 0` — authenticated over loopback via `GetExtendedTcpTable` peer PID checks.
- **Upstream-Friendly Diagnostics:** Built-in `COM1` serial log viewer with one-click **Copy Sanitized Bug Report** (automatically redacting Windows usernames and local paths).

## Screenshots
| Setup Wizard | VM Settings | COM1 Serial Log Viewer |
| :---: | :---: | :---: |
| ![Setup](docs/screenshots/setup.png) | ![Settings](docs/screenshots/settings.png) | ![COM1 Logs](docs/screenshots/com1_logs.png) |

## Verification & Windows SmartScreen
Releases are built deterministically on GitHub Actions with `SHA256SUMS` and **GitHub Artifact Attestations**. Because community builds are currently unsigned, Windows SmartScreen may show a warning on first run; you can verify the exact provenance of any release zip via GitHub CLI:
```powershell
gh attestation verify TryNT-windows-x86_64.zip --repo ScottMoore0/try-nt
```

## Building From Source (Windows 11)
```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p trynt
cargo build --release -p trynt-guest --target x86_64-pc-windows-gnu
.\scripts\trim-qemu.ps1
```

## Workspace Crates
- `crates/proto` — OS-neutral JSON-lines protocol, pluggable `Transport` trait, and pure-Rust `CF_DIB` ↔ PNG codec.
- `crates/vm` — OS-neutral VM lifecycle, WHPX check/UAC enablement, official LiberNT release downloader, QCOW2 overlay/reset, QMP client, `COM1` bug-report sanitizer, and `GetExtendedTcpTable` PID auth.
- `crates/guest-agent` — Standalone Win32 guest service (`x86_64-pc-windows-gnu`).
- `crates/app` — Native Win32 `TryNT.exe` launcher.
