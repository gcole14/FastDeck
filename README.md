# FastDeck

An ultra-lightweight, native Rust desktop app and USB HID controller for Elgato Stream Deck hardware—built directly on Windows HID (`windows-sys`), `WinHTTP`, and `eframe`/`egui` with zero C dependencies and no Qt/Chromium runtime.

## Features

- **Native Desktop Configurator (`fastdeck.exe`)**: Double-click to launch directly with no console window.
  - Live visual Stream Deck canvas matching the physical LCDs
  - **Drag-and-drop** key swapping, click to edit, double-click to test-press
  - **Pages & Folders manager**: add, rename, delete pages; create & navigate nested folders
  - **Interactive Hotkey Recorder** + manual modifier checkboxes (`Ctrl`, `Shift`, `Alt`, `Win`)
  - **Native Windows File Pickers** (`Browse...`) for icons (`PNG`/`JPG`/`WebP`/`BMP`/`GIF`) and executables
  - **Live Widgets**: Clock, CPU Sparkline, RAM Sparkline, and interactive Stopwatch Timer
  - **Quick-Assign Preset Bar**, Multi-Action builder, Multimedia controls, Open App/File/Folder, URL/Webhook, Hidden PowerShell commands, Unicode/Emoji Paste & Type, Brightness, and Sleep
  - **One-click Elgato `ProfilesV3` Importer** & automatic Elgato `StreamDeck.exe` conflict detection
  - **Single-Instance Lock + System Tray + Start with Windows** (`HKCU\...\Run\FastDeck`)
  - **Built-in One-Click Self-Updater**: automatically checks [GitHub Releases](https://github.com/gcole14/FastDeck/releases) on startup (and via **Settings → Check for Updates**), notifies you in-app when a new release is available, downloads `fastdeck.exe` with live progress, atomically swaps the binary, and restarts cleanly!

## Measured Comparison (Live MK.2 Scissor Keys `0FD9:00A5`)

| Metric | Elgato Stream Deck 8.0 | FastDeck (Desktop GUI) | FastDeck (Headless Daemon) |
|---|---:|---:|---:|
| Install / Binary Size | 453.5 MB | **~6.7 MB** (single `.exe`) | **~6.7 MB** (single `.exe`) |
| Running RAM (Working Set) | 837.6 MB (10 procs) | **~82–145 MB** (incl. OpenGL GPU ctx) | **11.3 MB** (4.3 MB private) |
| Startup + Config Load | Several seconds | **5.75 ms** | **5.75 ms** |
| Cold Render (15 keys) | — | **5.93 ms** (0.40 ms/key) | **5.93 ms** (0.40 ms/key) |
| Cached Page Switch (15 keys) | — | **0.009 ms** | **0.009 ms** |
| Full 15-Key USB HID Push | — | **4.28 ms** (0.29 ms/key) | **4.28 ms** (0.29 ms/key) |

## Usage

> Tip: Quit the official Elgato Stream Deck app first so both apps don't compete for key presses and display updates.

- **Launch Desktop App:** Double-click `fastdeck.exe`
- **Launch Minimized to Tray:** `fastdeck.exe --minimized`
- **Headless Ultra-Low-RAM Daemon (~11 MB):** `fastdeck.exe daemon`
- **CLI Tools:**
  ```powershell
  fastdeck.exe probe
  fastdeck.exe import-elgato --out fastdeck.toml
  fastdeck.exe check-update
  fastdeck.exe brightness 80
  fastdeck.exe reset
  fastdeck.exe bench --write-hw
  ```

## Shipping Updates (Auto-Delivered to App)

1. Bump `version` in `Cargo.toml` (e.g. `0.2.0`).
2. Commit, tag, and push:
   ```powershell
   git add -A
   git commit -m "Release v0.2.0"
   git tag v0.2.0
   git push origin main --tags
   ```
3. GitHub Actions automatically builds `fastdeck.exe` and publishes the release. Installed copies of FastDeck detect the new version automatically and show an in-app **Update & Restart** notification banner (and button under **Settings → Updates**).
