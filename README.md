<p align="center">
  <img src="gui/assets/io.github.thinkhub.ThinkHub.svg" width="112" alt="ThinkHub TH logo">
</p>

# ThinkHub

**Your ThinkPad, at a glance.** ThinkHub shows the battery, temperatures, fan, hardware and supported controls of a ThinkPad on Linux, in plain language. One Rust backend serves two apps with the same features: a **Qt 6** app and a **GTK 4 / libadwaita** app.

<p align="center">
  <img src="docs/images/qt-home.png" width="48%" alt="ThinkHub Qt: Home page">
  <img src="docs/images/qt-battery.png" width="48%" alt="ThinkHub Qt: Battery page with charge limit and charging mode">
</p>

<p align="center">
  <img src="docs/images/gtk-overview.png" width="48%" alt="ThinkHub GTK: Overview page">
  <img src="docs/images/gtk-battery.png" width="30%" alt="ThinkHub GTK: Batteries page, narrow layout">
</p>

<p align="center"><sub>Screenshots: ThinkPad X13 Gen 2i, openSUSE Tumbleweed. Qt captured offscreen with Breeze; GTK captured with GNOME-style libadwaita.</sub></p>

**Release 0.6.1.** Two packages, the same features: a Qt app and a GTK app. Both are unsigned and have been tested only on a ThinkPad X13 Gen 2i. Support depends on the model, kernel, firmware and installed services. See the [compatibility record](docs/COMPATIBILITY.md).

## Download and install

Download the packages from **[Releases](https://github.com/zakkyhidayat/ThinkHub/releases/tag/v0.6.1)** and verify them against `SHA256SUMS`:

```bash
sha256sum -c SHA256SUMS
```

Install **one** of the two apps. They share the command line tools and conflict with each other:

```bash
# Qt app
sudo rpm -Uvh thinkhub-qt-0.6.1-1.tumbleweed.x86_64.rpm

# GTK app
sudo rpm -Uvh thinkhub-gtk-0.6.1-1.tumbleweed.x86_64.rpm
```

To switch from one to the other, remove the first one before installing the second: `sudo rpm -e thinkhub-qt` (or `thinkhub-gtk`). Upgrading from the earlier 0.6.0 `thinkhub` package is automatic.

Both packages are for **64-bit Intel/AMD (`x86_64`)** on **openSUSE Tumbleweed**. Other distributions need a source build. Open **ThinkHub** from your app menu, or run `thinkhub-qt` or `thinkhub`. Package installation requires administrator authorization; simply opening the dashboard does not.

Earlier GTK packages (0.5.1) are listed on the [older preview release](https://github.com/marioyordanov20039-debug/ThinkHub/releases/tag/v0.5.1-preview.1).

**[Full installation guide](docs/INSTALL.md)** covers source builds, distro dependencies, optional fwupd/power services, upgrades, removal and troubleshooting.

## Features

Both apps show the same things:

- **Home:** a one-sentence status, and the current battery, power source, performance mode, processor temperature and fan.
- **Battery:** charge, health, capacity and cycles for each battery. The charge limit has two handles in 5% steps: charging starts again below one value and stops at the other, with a mark every 10%. The charging mode can be normal or paused while plugged in. Changes are staged and applied with the **Apply** button after you confirm. Leaving the page, or closing the window, with unapplied changes asks you to apply, discard, or cancel.
- **Performance & Temperature:** choose a performance mode, see temperature sensors and fan speed, and see which other power tools are running.
- **Screen & Input:** connected screens, keyboard, mouse and touchpad.
- **About This ThinkPad:** model, machine type, operating system, processor, memory, graphics and storage.
- **BIOS & Updates:** BIOS version and settings. Current values are read with administrator approval. Choice-based options can be changed with the command line; changes take effect after a restart.
- **Health Check:** detected features, notices that could not be read, your saved settings, and a diagnostic report to share (program names that hold power modes are removed).
- **Notifications:** a warning when the battery is low and unplugged, and a message when it is fully charged on the charger (needs `notify-send`).

Battery and performance changes always ask for confirmation first and then ask for administrator approval. Nothing changes on the laptop until you press Apply or confirm a change. Saved settings are stored in ThinkHub only and are never applied to the laptop automatically.

### GTK app extras

- **Firmware updates:** check for BIOS updates, refresh the fwupd catalog, and an experimental, guarded BIOS update preparation workflow for supported LVFS releases. See [BIOS_UPDATES.md](docs/BIOS_UPDATES.md).
- **Customize:** light/dark themes and an accent that either follows your desktop's accent color or uses one of eight presets or a custom color.
- **Feedback:** **Send Feedback…** from the main menu opens a reviewed message in your email app. See [the feedback workflow](docs/FEEDBACK.md).
- **Search and shortcuts:** filter pages from the search button (Ctrl+F), jump with Alt+1…7, refresh with F5, and see every shortcut in the main menu. The window adapts to narrow sizes like GNOME Settings.

<p align="center">
  <img src="docs/images/customize-dark.png" width="48%" alt="Customize: theme and accent color">
  <img src="docs/images/menu.png" width="48%" alt="Main menu: feedback, issue reporting, shortcuts and About">
</p>

No telemetry, account or cloud service is required. Normal monitoring reads local data. Firmware catalog refresh/download and explicitly requested system integrations use the relevant system services. Missing readings stay unavailable instead of being guessed.

## Controls and BIOS safety

Hardware changes require a fresh preview, validation and explicit confirmation. Privileged sysfs and BIOS operations use a root-owned, version-matched helper and the system's polkit authorization dialog; the apps stay unprivileged. Known overlapping controllers such as TLP, tuned, thinkfan or unofficial Vantage can block relevant changes. ThinkHub does not stop them automatically.

BIOS options: only an allowlist of choice-based options can be changed, and only with the command line (`thinkpad-dashboard apply`). ThinkHub refuses changes while a BIOS password is set and never handles passwords. Changes take effect after a restart and are reported as not verified until then.

**BIOS update preparation is experimental and has not completed a physical flash/reboot validation.** It requires supported fwupd commands, trusted stable LVFS metadata, external power, sufficient battery charge, an explicit risk acknowledgement and system administrator authorization. The warning explains interruption risks and encryption recovery preparation. ThinkHub never sees or stores your password and never reboots automatically. Unsupported/older fwupd clients are blocked with an explanation. Read [BIOS_UPDATES.md](docs/BIOS_UPDATES.md) before using this feature.

Manual fan curves, general BIOS editing from the apps, automatic startup/resume application, general desktop pointer settings and display-mode changes are not implemented. Detection of an interface does not guarantee that firmware will accept a write.

## Build and contribute

Requires Linux and **Rust 1.85+**. The backend builds with `cargo build --release --locked` and needs no GUI libraries.

**Qt 6 app:** needs Qt 6.5+ (Widgets, Qml, Quick), CMake 3.21+, and KDE Frameworks' Kirigami (`kf6-kirigami-imports` on openSUSE). See [qt/README.md](qt/README.md).

```sh
cmake -S qt -B qt/build -DCMAKE_BUILD_TYPE=Release
cmake --build qt/build -j
THINKHUB_CLI="$PWD/target/release/thinkpad-dashboard" ./qt/build/thinkhub-qt
```

**GTK 4 app:** needs GTK 4.10+ and **libadwaita 1.8+** development libraries. On openSUSE Tumbleweed: `sudo zypper install gtk4-devel libadwaita-devel`. Other distributions: see the [distro-specific source-build instructions](docs/INSTALL.md#build-from-source).

```sh
cargo build --manifest-path gui/Cargo.toml --release --locked
THINKHUB_CLI_PATH=/usr/bin/thinkpad-dashboard cargo build --manifest-path gui/Cargo.toml --release --locked
```

Use `THINKHUB_CLI_PATH=/usr/bin/thinkpad-dashboard` for builds that are packaged, so the app finds the installed CLI.

Checks:

```sh
cargo test --locked
cargo test --manifest-path gui/Cargo.toml --locked
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --manifest-path gui/Cargo.toml --locked --all-targets -- -D warnings
cargo fmt --check
cargo fmt --manifest-path gui/Cargo.toml --check
```

CI builds native packages in Ubuntu 22.04, Debian 12, Fedora 43 and rolling Arch containers, installs them and launches the GUI under a virtual display. Synthetic tests and container smoke tests do not validate hardware writes, real desktop authorization, suspend/resume or BIOS flashing. Release verification details are in the [release checklist](docs/RELEASE.md).

Reports from more ThinkPad generations, Intel/AMD platforms and desktops are welcome. [Open an issue](https://github.com/marioyordanov20039-debug/ThinkHub/issues) with your model (without serial number), distro, kernel and what worked or failed. Review diagnostics before sharing; never post passwords, serial numbers, recovery keys or raw firmware logs. See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

Developer references: [architecture](docs/ARCHITECTURE.md), [backend CLI](docs/CLI.md), [GUI](docs/GUI.md), [feature limits](docs/READINESS.md) and [roadmap](docs/PLAN.md).

## License and independence

ThinkHub code and its original TH icon are available under the [MIT License](LICENSE). Third-party dependencies retain their own licenses; the apps link the distro's GTK or Qt libraries. ThinkHub is an independent community project, not affiliated with or endorsed by Lenovo. ThinkPad is a Lenovo trademark.
