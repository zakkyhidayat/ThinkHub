# ThinkHub — Qt 6 frontend

A Qt 6 version of the ThinkHub dashboard, built with Kirigami and the KDE desktop style and laid
out like KDE System Settings. It is a second frontend for the same Rust backend that the GTK4 app
uses: it runs the unprivileged `thinkpad-dashboard status` command every five seconds and shows the
JSON snapshot. It never runs as root and does not change any hardware setting.

## Requirements

- Linux, Qt 6.5+ (Widgets, Qml, Quick), CMake 3.21+, a C++20 compiler
- KDE Frameworks 6: Kirigami and qqc2-desktop-style (runtime)
- Breeze style and icons for the System Settings look
- The ThinkHub backend (`thinkpad-dashboard`), built from this repository:

```sh
cargo build --release --locked          # from the repository root
```

Install the backend the way the GTK app expects (`scripts/install-local.sh`), or point the Qt
app at a build with `THINKHUB_CLI` (see below).

## Build

```sh
cmake -S qt -B qt/build -DCMAKE_BUILD_TYPE=Release
cmake --build qt/build -j
```

Build packages on openSUSE:

```sh
sudo zypper install cmake gcc-c++ qt6-quick-devel qt6-widgets-devel kf6-kirigami-imports kf6-qqc2-desktop-style
```

## Run

```sh
THINKHUB_CLI="$PWD/target/release/thinkpad-dashboard" ./qt/build/thinkhub-qt
```

Without `THINKHUB_CLI` the app uses `/usr/local/bin/thinkpad-dashboard`, the same fixed path as
the GTK app.

| Variable | Purpose |
| --- | --- |
| `THINKHUB_CLI` | Backend binary to run (default `/usr/local/bin/thinkpad-dashboard`) |
| `THINKHUB_QT_CAPTURE_DIR` | Render each page to `page-N.png` in this directory after the first reading, then exit (a visual smoke check, like the GTK `THINKPAD_DASHBOARD_CAPTURE_DIR`) |

Headless smoke test:

```sh
QT_QPA_PLATFORM=offscreen THINKHUB_QT_CAPTURE_DIR=/abs/output/dir ./qt/build/thinkhub-qt
```

## Pages and shortcuts

Quick Settings, Batteries, Power & Thermals, Display & Monitor, Mouse & Keyboard,
About this System, Firmware, Diagnostics. `Alt+1`…`Alt+8` switch pages, `Ctrl+F` searches, `F5`
refreshes, `Ctrl+W` closes and `Ctrl+Q` quits.

Colours, theme and accent follow the desktop.

## What is not in the Qt version yet

This version is read-only. The following GTK features are not ported:

- Battery charge thresholds and charge modes (preview and apply)
- Power-profile switching and the reversible power test
- Backlight and keyboard-light controls, TrackPoint settings
- BIOS update checks and guarded preparation (fwupd)
- Send Feedback dialog, compact narrow layout, theme and accent choice

Hardware changes stay available through the GTK app and the `thinkpad-dashboard` CLI, which
require a fresh preview, validation and administrator authorization.
