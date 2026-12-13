# FastDeck

An ultra-lightweight, native Rust desktop app and USB HID controller for Elgato Stream Deck hardware—built directly on Windows HID (`windows-sys`), `WinHTTP`, and `eframe`/`egui` with zero C dependencies and no Qt/Chromium runtime.

## Features

- **Native Desktop Configurator (`fastdeck.exe`)**: Double-click to launch directly with no console window.
  - Live visual Stream Deck canvas matching the physical LCDs
  - **Drag-and-drop** key swapping, click to edit, double-click to test-press
  - **Pages & Folders manager**: add, rename, delete pages; create & navigate nested folders
  - **Interactive Hotkey Recorder** + manual modifier checkboxes (`Ctrl`, `Shift`, `Alt`, `Win`)
  - **Native Windows File Pickers** (`Browse...`) for icons (`PNG`/`JPG`/`WebP`/`BMP`/`GIF`) and executables
  - **Live Widgets**: Clock, CPU Sparkline, RAM Sparkline, interactive Stopwatch Timer, and liquid AI usage gauges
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

## Install

Download **`FastDeck-Setup.exe`** from the [latest release](https://github.com/gcole14/FastDeck/releases/latest). It installs for your user only (no admin prompt) into `%LOCALAPPDATA%\Programs\FastDeck`, adds a Start Menu shortcut and an uninstall entry, and can start FastDeck with Windows. Prefer a portable copy? Download `fastdeck.exe` instead.

On first launch FastDeck imports your Elgato Stream Deck profiles if it finds any. Otherwise it starts with the bundled layout ([`assets/default.toml`](assets/default.toml)): a live dashboard (ping, network, CPU, GPU, RAM, AI usage), an Apps page, a Links folder, and auto-switching Discord and League of Legends pages. App shortcuts for apps that aren't installed are left out.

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

## AI usage widgets

Select a key, open **Live widget**, and choose **Codex**, **Claude**, or **Antigravity (Gemini)**. Pick **5 hours** or **Weekly**, then **Save to deck**. The default is 18 FPS. Lower the frame rate on slower hardware. Expand **Development preview** in the desktop inspector to try a simulated level without changing the live reading or sending it to the deck.

White numbers show the percentage remaining. A dash means there is no current reading. The most recent successful reading is usable until its reported reset or ten minutes after collection, whichever comes first. A reset requires fresh provider data. Empty, full and unavailable keys refresh at most once a second once settled. Only keys on the active deck page animate.

- **Codex** uses the signed-in Codex CLI and [app-server account rate limits](https://developers.openai.com/codex/app-server/). FastDeck reads the 300-minute and 10,080-minute windows.
- **Antigravity** uses the signed-in Antigravity CLI. Run `agy usage --json` to check support. FastDeck reads the Gemini group only, excluding the separate Claude and GPT buckets.
- **Claude** reads your signed-in Claude Code subscription usage automatically (via `~/.claude/.credentials.json`) and also supports optional [Claude Code status-line data](https://code.claude.com/docs/en/statusline) for instant updates in interactive CLI sessions. Select Claude in the desktop inspector and click **Copy Claude settings snippet** if you also want status-line pushes to `%LOCALAPPDATA%\FastDeck\claude-usage.json`.

Keep `codex.exe` and `agy.exe` on the PATH available to FastDeck. FastDeck checks these CLIs every two minutes while needed, and checks the Claude file every three seconds. Each provider shares one cache across keys. The app never runs a model prompt to check usage.

Run `cargo test` for offline checks. Run `cargo test usage::tests::live -- --ignored` with signed-in CLIs for live AI checks. Run `cargo test proof -- --ignored` to generate `target/liquid-proof.png`, or `cargo test sysmon_proof -- --ignored` to generate `target/sysmon-proof.png`.

## System Monitoring widgets

Select a key, open **Live widget → System Monitoring**, and choose **CPU** (red), **GPU** (green), or **RAM** (orange). Each widget renders an animated gradient area-wave graph backed by native Windows telemetry refreshed every second and shared across all widget instances:

- **CPU**: System-wide utilization across all cores via `GetSystemTimes`.
- **GPU**: Hardware GPU utilization across NVIDIA, AMD, and Intel GPUs via DXGI adapter enumeration and Windows PDH `GPU Engine` counters, with per-key GPU selection on multi-GPU systems.
- **RAM**: Physical memory utilization calculated from total and available physical memory via `GlobalMemoryStatusEx`.

## Network Monitoring widgets

Select a key, open **Live widget → Network Monitoring**, and choose **Ping** (red), **Download Speed** (blue), or **Upload Speed** (purple):

- **Ping**: Lightweight in-process ICMP echo probes via `iphlpapi.dll` (`IcmpSendEcho`, no `ping.exe` spawning) every 1.5s to a configurable host (default `1.1.1.1`) with configurable latency range (`150 ms` default) and spike highlighting.
- **Download / Upload Speed**: Live 64-bit OS interface byte counters via `GetIfTable2` + `GetBestInterface` every 1s with adapter selection (`Auto` or any interface), adaptive rolling ceiling or fixed max Mbps scale, and optional manual speed calibration in the desktop inspector.
- Run `cargo test netmon_proof -- --ignored` to generate `target/netmon-proof.png`.

## Elgato Marketplace (personal testing)

Click **Marketplace** in the sidebar, then **Open Elgato Marketplace**. FastDeck opens Elgato's own site in a WebView2 window; sign in with your Elgato account, get an item (free or bought), and press **Open in Stream Deck**. The item installs into FastDeck's library (`%APPDATA%\FastDeck\Marketplace`) instead of the official app. Elgato's server only hands out items your account owns.

- **Icon packs**: pick icons from the grid button next to *Upload* in the key inspector (PNG/JPG/WebP; SVG icons aren't supported yet).
- **Profiles**: **Add as pages** converts the profile into FastDeck pages.
- **Plugins**: stored and listed; they run once FastDeck has a plugin host.
- Already have a `.streamDeckIconPack` / `.streamDeckProfile` / `.streamDeckPlugin` file? Use **Install a downloaded file**, or `fastdeck marketplace install <file>`.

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
