# Install ThinkHub

ThinkHub is the Qt 6 app, a KDE Plasma tray applet, the matching `thinkpad-dashboard` command line tool and a restricted polkit helper. The package is for **x86_64 Linux on openSUSE Tumbleweed** (also built for Fedora 43 with the RPM script). Do not install it on ARM, aarch64 or 32-bit machines.

## 1. Build the RPM

Build on the distro you install on. Packages are not yet published on the release page.

```sh
sudo zypper install cmake gcc-c++ qt6-quick-devel qt6-widgets-devel kf6-kirigami-imports kf6-qqc2-desktop-style
cargo build --release --locked
cmake -S qt -B dist/qt-build -DCMAKE_BUILD_TYPE=Release -DTHINKHUB_CLI_PATH=/usr/bin/thinkpad-dashboard
cmake --build dist/qt-build -j
python3 scripts/package-native.py --baseline tumbleweed
```

The RPM is written to `dist/thinkhub-qt-<version>-1.tumbleweed.x86_64.rpm`. Build as your normal user, never with sudo.

## 2. Install

```sh
sudo zypper install ./dist/thinkhub-qt-0.6.2-1.tumbleweed.x86_64.rpm
```

Upgrading from the earlier 0.6.0 `thinkhub` package is automatic. The package also replaces an installed `thinkhub-gtk` package, because the GTK app is no longer part of ThinkHub.

## 3. Launch and optional integrations

Search for **ThinkHub** in your desktop's application menu, or run:

```sh
thinkhub-qt
```

Run it as your normal user, never `sudo thinkhub-qt`. A graphical Wayland or X11 session is required. The command line tool works without a GUI.

**Tray applet:** after installing, add **ThinkHub Power & Battery** to the Plasma system tray in the tray settings (Entries). It shows the battery level, the power profile, the charge limit and charging mode, and a manual sleep block.

Reading ordinary hardware information does not require root. Applying privileged controls requires a working desktop **polkit authentication agent**. KDE normally supplies one. ThinkHub does not install a permissive policy, bypass authentication or start an agent for you.

Optional firmware support:

| Distro | Install fwupd |
| --- | --- |
| openSUSE | `sudo zypper install fwupd` |
| Fedora | `sudo dnf install fwupd` |

Installing fwupd is not a BIOS update. See [the BIOS workflow](BIOS_UPDATES.md).

Power-profile switching uses an already-running service compatible with power-profiles-daemon and the optional `busctl` command from systemd. ThinkHub does not replace, start or stop your power manager. Do not install multiple competing power managers to enable a button. Sensor and battery interfaces depend on kernel drivers such as `thinkpad_acpi`; ThinkHub does not change module parameters automatically.

## Updates and uninstall

The app has no self-updater. Download or build a newer matching package and install it with the same command. The Qt app, backend and helper are upgraded together.

Remove the package with:

```sh
sudo zypper remove thinkhub-qt
```

Package removal does not delete user preferences in `~/.config/thinkhub` and `~/.config/thinkpad-dashboard`. It does not remove unrelated power or firmware services, or undo hardware settings already applied.

## Troubleshooting

- **The app cannot find the backend / version mismatch:** reinstall the complete matching package. Never run a helper by itself with elevated privileges.
- **No authorization dialog:** check your desktop's polkit agent. Do not run the app as root.
- **A control is blocked:** read its conflict message. TLP, tuned, Vantage, thinkfan or another service may own that interface. ThinkHub will not stop them automatically.
- **Missing battery/fan/TrackPoint controls:** detection is capability-based. Some ThinkPads expose different interfaces or no control at all. Missing does not mean the package installed incorrectly.
- **BIOS preparation unavailable:** check AC, each battery, catalog age and the fwupd version. Read-only inventory does not prove update support. No physical firmware flash was validated for this release.
- **Tray applet missing from the Plasma tray:** add it in the tray settings, or restart Plasma with `kquitapp6 plasmashell; kstart plasmashell`.

When reporting a bug, include distro/version, kernel, desktop and ThinkPad model without serial number. Review command output before posting it. [Compatibility and known limits](COMPATIBILITY.md) distinguish actual hardware tests from container checks.
