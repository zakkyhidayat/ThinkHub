<p align="center">
  <img src="data/icons/io.github.thinkhub.ThinkHub.svg" width="112" alt="ThinkHub TH logo">
</p>

# ThinkHub

ThinkHub-qt is a fork of ThinkHub. The original app used GTK. This fork replaces it with a Qt 6 app and a KDE Plasma tray applet, and the GTK version is no longer in this repository. Both the Qt app and the applet offer the same battery controls, with a Rust backend doing the work underneath.

ThinkHub shows the battery, temperatures, fan, and hardware details of a ThinkPad on Linux, in plain language, and lets you change the controls your model supports.

I built it with AI help as a personal hobby project and keep it updated when I can. It was developed on a ThinkPad X13 Gen 2i running openSUSE Tumbleweed, the only machine it has been tested on. On other models, what you see depends on the kernel, firmware, and installed services.

<p align="center">
  <img src="docs/images/qt-home.png" width="48%" alt="ThinkHub Qt: Home page">
  <img src="docs/images/qt-battery.png" width="48%" alt="ThinkHub Qt: Battery page with charge limit and charging mode">
</p>

<p align="center">
  <img src="docs/images/qt-tray-applet.png" width="40%" alt="ThinkHub Power & Battery tray applet: power profile, battery, charge limit, charging mode and sleep block">
</p>

<p align="center"><sub>Screenshots: ThinkPad X13 Gen 2i, openSUSE Tumbleweed with Breeze and Plasma 6.</sub></p>

**Release 0.6.2** is a test build of `thinkhub-qt`, packaged for openSUSE Tumbleweed, Fedora 44 and 45, Ubuntu 26.10, Debian 13 and Arch Linux. The RPM packages are signed with the project's release key; the `.deb` packages are not. It has been tested only on a ThinkPad X13 Gen 2i. Support depends on the model, kernel, firmware and installed services. See the [compatibility record](docs/COMPATIBILITY.md).

## Install

Download the package for your distro from the [0.6.2 release](https://github.com/zakkyhidayat/ThinkHub-qt/releases/tag/v0.6.2), then install it:

```bash
# openSUSE Tumbleweed
sudo zypper install ./thinkhub-qt-0.6.2-1.tumbleweed.x86_64.rpm

# Fedora 44 (use the fedora45 file on Fedora 45)
sudo dnf install ./thinkhub-qt-0.6.2-1.fedora44.x86_64.rpm

# Ubuntu 26.10
sudo apt install ./thinkhub-qt_0.6.2-1_ubuntu2610_amd64.deb

# Debian 13
sudo apt install ./thinkhub-qt_0.6.2-1_debian13_amd64.deb

# Arch Linux
sudo pacman -U ./thinkhub-qt-0.6.2-1-x86_64.pkg.tar.zst
```

For the RPM packages, import the release key first with `sudo rpm --import thinkhub-release-key.asc`, and check the signature with `rpm -K`. Verify every download with `sha256sum -c SHA256SUMS`. To build packages yourself, see the build section below.


Open **ThinkHub** from your app menu, or run `thinkhub-qt`. To use the battery tray applet, add **ThinkHub Power & Battery** in the Plasma system tray settings. Installing the package asks for administrator approval. Opening the dashboard does not.

**[Full installation guide](docs/INSTALL.md)** covers the build steps, optional fwupd and power services, upgrades, removal and troubleshooting.

## Features

- **Home:** a one-sentence status, and the current battery, power source, performance mode, processor temperature and fan.
- **Battery:** charge, health, capacity and cycles for each battery. The charge limit has two handles in 5% steps: charging starts again below one value and stops at the other, with a mark every 10%. The charging mode can be normal or paused while plugged in. Changes are staged and applied with **Apply** after you confirm.
- **Performance & Temperature:** choose a performance mode, see temperature sensors and fan speed, and see which other power tools are running.
- **Screen & Input:** connected screens, keyboard, mouse and touchpad.
- **About This ThinkPad:** model, machine type, operating system, processor, memory, graphics and storage.
- **BIOS & Updates:** BIOS version and settings. Current values are read with administrator approval. Choice-based options can be changed with the command line; changes take effect after a restart.
- **Health Check:** detected features, notices that could not be read, your saved settings, and a diagnostic report to share (program names that hold power modes are removed).
- **Notifications:** a warning when the battery is low and unplugged, and a message when it is fully charged on the charger (needs `notify-send`).
- **Tray applet:** the battery icon follows the charge level, charging state and power profile. Scroll on it to change the power profile, middle-click to block or allow sleep and screen locking, and turn on the battery percentage on the icon from its right-click menu.

Battery and performance changes always ask for confirmation first and then ask for administrator approval. Nothing changes on the laptop until you press Apply or confirm a change. Saved settings are stored in ThinkHub only and are never applied to the laptop automatically.

ThinkHub has no telemetry and needs no account or cloud service. Monitoring reads local data. When a reading is missing, ThinkHub shows it as unavailable instead of guessing.

## Controls and BIOS safety

Hardware changes require a fresh preview, validation and explicit confirmation. Privileged sysfs and BIOS operations use a root-owned, version-matched helper and the system's polkit authorization dialog; the app stays unprivileged. Known overlapping controllers such as TLP, tuned, thinkfan or unofficial Vantage can block relevant changes. ThinkHub does not stop them automatically.

BIOS options: only an allowlist of choice-based options can be changed, and only with the command line (`thinkpad-dashboard apply`). ThinkHub refuses changes while a BIOS password is set and never handles passwords. Changes take effect after a restart and are reported as not verified until then.

Manual fan curves, general BIOS editing from the app, automatic startup/resume application, general desktop pointer settings and display-mode changes are not implemented. Detection of an interface does not guarantee that firmware will accept a write.

## Build and contribute

Requires Linux and **Rust 1.85+**. The backend builds with `cargo build --release --locked` and needs no GUI libraries.

**Qt 6 app:** needs Qt 6.5+ (Widgets, Qml, Quick), CMake 3.21+, and KDE Frameworks' Kirigami 6 (`kf6-kirigami-imports` on openSUSE, `kf6-kirigami` on Fedora, `qml6-module-org-kde-kirigami` on Debian and Ubuntu). See [qt/README.md](qt/README.md).

```sh
cargo build --release --locked
cmake -S qt -B dist/qt-build -DCMAKE_BUILD_TYPE=Release -DTHINKHUB_CLI_PATH=/usr/bin/thinkpad-dashboard
cmake --build dist/qt-build -j
python3 scripts/package-native.py --baseline tumbleweed   # or fedora44, fedora45, ubuntu2610, debian13
```

Run the packaging step on the distro the package is for. The script writes into `dist/`.

Use `THINKHUB_CLI_PATH=/usr/bin/thinkpad-dashboard` for builds that are packaged, so the app finds the installed CLI.

Checks:

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
```

CI runs the backend tests, formatting and Clippy, and a portable build with a read-only smoke test. Native packages are not built in CI yet. Synthetic tests do not validate hardware writes, real desktop authorization, suspend/resume or BIOS flashing. Release verification details are in the [release checklist](docs/RELEASE.md).

Reports from more ThinkPad generations, Intel/AMD platforms and desktops are welcome. [Open an issue](https://github.com/marioyordanov20039-debug/ThinkHub/issues) with your model (without serial number), distro, kernel and what worked or failed. Review diagnostics before sharing; never post passwords, serial numbers, recovery keys or raw firmware logs. See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

Developer references: [architecture](docs/ARCHITECTURE.md), [backend CLI](docs/CLI.md) and [roadmap](docs/PLAN.md).

## Origin, license and independence

ThinkHub was started by [marioyordanov20039-debug](https://github.com/marioyordanov20039-debug/ThinkHub), whose commits make up the project's early history. This repository, [zakkyhidayat/ThinkHub-qt](https://github.com/zakkyhidayat/ThinkHub-qt), carries the work forward, including the Qt 6 app and the tray applet.

This is a personal hobby project, built with help from AI tools. It is updated when needed, not on a fixed schedule.

ThinkHub code and its original TH icon are available under the [MIT License](LICENSE). Third-party dependencies retain their own licenses; the app links the distro's Qt and KDE Frameworks libraries. ThinkHub is an independent community project, not affiliated with or endorsed by Lenovo. ThinkPad is a Lenovo trademark.
