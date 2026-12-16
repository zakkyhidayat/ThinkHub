# ThinkHub — Qt 6 frontend

The ThinkHub dashboard, built with Kirigami and the KDE desktop style and laid out like KDE System
Settings. It runs the unprivileged `thinkpad-dashboard status` command every five seconds and shows
the JSON snapshot. It never runs as root and does not change any hardware setting. The Plasma system
tray applet in `applet/` uses the same backend.

## Requirements

- Linux, Qt 6.5+ (Widgets, Qml, Quick), CMake 3.21+, a C++20 compiler
- KDE Frameworks 6: Kirigami and qqc2-desktop-style (runtime)
- Breeze style and icons for the System Settings look
- The ThinkHub backend (`thinkpad-dashboard`), built from this repository:

```sh
cargo build --release --locked          # from the repository root
```

Point the app at a build with `THINKHUB_CLI` (see below), or install the packaged backend in
`/usr/bin/thinkpad-dashboard`.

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

Without `THINKHUB_CLI` the app uses `/usr/local/bin/thinkpad-dashboard`.

| Variable | Purpose |
| --- | --- |
| `THINKHUB_CLI` | Backend binary to run (default `/usr/local/bin/thinkpad-dashboard`) |
| `THINKHUB_QT_CAPTURE_DIR` | Render each page to `page-N.png` in this directory after the first reading, then exit (a visual smoke check) |

Headless smoke test:

```sh
QT_QPA_PLATFORM=offscreen THINKHUB_QT_CAPTURE_DIR=/abs/output/dir ./qt/build/thinkhub-qt
```

## Pages and shortcuts

Home, Battery, Performance & Temperature, Screen & Input, About This ThinkPad, BIOS & Updates,
Health Check. `Alt+1`…`Alt+7` switch pages, `Ctrl+F` searches, `F5` refreshes, `Ctrl+W` closes
and `Ctrl+Q` quits.

Battery settings (charge limit, charging mode) are staged. **Apply** confirms them and asks for
administrator approval. Leaving the page with unapplied changes asks you to apply, discard, or cancel.
Performance mode changes ask for confirmation first and then for administrator approval.

Colours, theme and accent follow the desktop. Saved preferences are stored in ThinkHub only and are
never applied to the laptop automatically.

## What is not in the Qt version yet

- Backlight and keyboard-light controls, TrackPoint settings
- BIOS update checks and guarded preparation (fwupd)
- Send Feedback dialog, compact narrow layout, custom accent colours, light/dark theme choice
- Writing BIOS options from the GUI (the CLI can change choice-based options)

Hardware changes that are not listed above stay available through the `thinkpad-dashboard` CLI,
which requires a fresh preview, validation and administrator authorization.
