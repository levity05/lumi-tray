<div align="center">

# ☀️ LumiTray

**Lightweight native Windows tray utility in Rust for monitor brightness, resolution, and refresh rate control.**

[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?style=flat-square&logo=windows&logoColor=white)](https://github.com/levity05/lumi-tray/releases)
[![Language](https://img.shields.io/badge/Rust-100%25-DEA584?style=flat-square&logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-MIT-2ea44f?style=flat-square)](LICENSE)
[![Size](https://img.shields.io/badge/Binary-~3.1%20MB-555555?style=flat-square)](https://github.com/levity05/lumi-tray/releases)

**English** · [Русский](README.ru.md)

</div>

---

## ✨ Overview

**LumiTray** is a fast, EarTrumpet-inspired system tray flyout for Windows built purely in Rust (`eframe` + native Win32 APIs). No Electron, no WebView2, no background bloat — just a single ~3 MB portable executable that gives you instant control over every connected display.

## 📸 Screenshots

> Upload your screenshots to `docs/screenshots/` (`dark.png`, `light.png`, `settings.png`) — they will automatically appear here.

| Dark Theme | Light Theme | Settings |
| :---: | :---: | :---: |
| ![Dark Theme](docs/screenshots/dark.png) | ![Light Theme](docs/screenshots/light.png) | ![Settings](docs/screenshots/settings.png) |

---

## 🚀 Features

| Feature | Details |
| :--- | :--- |
| **Master & Per-Monitor Brightness** | Control all monitors together from the accent header bar or individually with **5% step** snapping (`1% / 5% / 10%` configurable) and **mouse wheel** support. |
| **Hardware + Fallback Support** | Automatically detects **DDC/CI** (external monitors), **WMI** (built-in laptop displays), and optional **Software Gamma** fallback so every screen works. |
| **Per-Monitor Resolution & Hz** | Independently switch resolution and refresh rate (e.g., `200 Hz`, `144 Hz`, `60 Hz`) for each display directly from the tray. |
| **Safe Display Switching** | Pre-validates modes with `CDS_TEST`, filters interlaced / `<50 Hz` modes, re-stitches multi-monitor positions to avoid desktop gaps, and includes a **15-second auto-revert confirmation** before writing to the registry. |
| **Dark & Light Themes** | Instant one-click switch between native Windows Dark and Light themes. |
| **Zero-Lag Async Worker** | DDC/CI I2C calls run on a coalescing background thread so dragging sliders stays buttery smooth. |
| **Windows Autostart & Config** | Optional start with Windows (`--minimized`) via `HKCU\...\Run` and persistent JSON config in `%APPDATA%\LumiTray\LumiTray\config\config.json`. |

---

## 📥 Installation

### Download Prebuilt Binary
1. Grab the latest `lumi-tray.exe` from the [Releases](https://github.com/levity05/lumi-tray/releases) page.
2. Put it in any folder and run it — no installer required.
3. Click the **gear icon (⚙)** in the flyout to enable **Start with Windows**.

### Build from Source
Requires [Rust](https://rustup.rs/) (MSVC toolchain on Windows):

```powershell
git clone https://github.com/levity05/lumi-tray.git
cd lumi-tray
cargo build --release
```

The standalone executable will be built at:
```text
target\release\lumi-tray.exe
```

---

## 🖱️ Controls

- **Left-click tray icon** — Open / close the flyout panel above the taskbar.
- **Right-click tray icon** — Quick context menu (Open, Toggle Theme, Refresh Monitors, Settings, Exit).
- **Scroll wheel over any slider** — Adjust brightness by `±step%`.
- **`Esc` or click outside** — Auto-hide the flyout.

---

## 🛠️ Tech Stack

- **GUI:** [`eframe`](https://github.com/emilk/egui) / `egui` (`glow` OpenGL backend) + native Windows `Segoe UI` font
- **System Tray:** [`tray-icon`](https://github.com/tauri-apps/tray-icon) + [`muda`](https://github.com/tauri-apps/muda)
- **Win32 APIs:** [`windows`](https://github.com/microsoft/windows-rs) (`dxva2` DDC/CI, COM WMI `WmiMonitorBrightness`, `ChangeDisplaySettingsExW`, `DisplayConfig`, Registry)

---

## 📄 License

This project is licensed under the **MIT License** — see the [LICENSE](LICENSE) file for details. You are free to use, modify, and distribute this software.
