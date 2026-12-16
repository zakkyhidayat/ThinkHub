#!/usr/bin/env python3
"""Package the built Qt app, backend and helper as an RPM. Run on the target distro, without hardware writes."""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[1]
APP_ID = 'io.github.thinkhub.ThinkHub'
VERSION = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
URL = 'https://github.com/marioyordanov20039-debug/ThinkHub'
APPLET = ROOT / 'qt/applet/org.thinkhub.tray'


def copy(source, root, destination, mode=0o644):
    target = root / destination.lstrip('/')
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def stage(root, qt_binary):
    if not qt_binary.is_file() or b'/usr/bin/thinkpad-dashboard' not in qt_binary.read_bytes():
        raise SystemExit('Build the Qt app with -DTHINKHUB_CLI_PATH=/usr/bin/thinkpad-dashboard before packaging.')
    if not (APPLET / 'metadata.json').is_file():
        raise SystemExit(f'Plasma tray applet is missing: {APPLET}. Commit it before packaging.')
    for source, destination in [
        (qt_binary, '/usr/bin/thinkhub-qt'),
        ('target/release/thinkpad-dashboard', '/usr/bin/thinkpad-dashboard'),
        ('target/release/thinkpad-dashboard-helper', '/usr/libexec/thinkpad-dashboard/thinkpad-dashboard-helper'),
    ]:
        copy(source if isinstance(source, Path) else ROOT / source, root, destination, 0o755)
    copy(ROOT / 'data/io.github.thinkpaddashboard.control.policy', root,
         '/usr/share/polkit-1/actions/io.github.thinkpaddashboard.control.policy')
    copy(ROOT / 'LICENSE', root, '/usr/share/licenses/thinkhub/LICENSE')
    copy(ROOT / 'THIRD_PARTY_NOTICES.txt', root, '/usr/share/licenses/thinkhub/THIRD_PARTY_NOTICES.txt')
    for name in ('README.md', 'docs/INSTALL.md', 'docs/BIOS_UPDATES.md', 'docs/COMPATIBILITY.md'):
        copy(ROOT / name, root, '/usr/share/doc/thinkhub/' + Path(name).name)
    for icon in (ROOT / 'data/icons').glob('*/*.png'):
        copy(icon, root, f'/usr/share/icons/hicolor/{icon.parent.name}/apps/{icon.name}')
    copy(ROOT / f'data/icons/{APP_ID}.svg', root, f'/usr/share/icons/hicolor/scalable/apps/{APP_ID}.svg')
    # The Plasma system tray applet ships with the Qt package.
    for source in sorted(APPLET.rglob('*')):
        if source.is_file():
            copy(source, root, '/usr/share/plasma/plasmoids/org.thinkhub.tray/' + source.relative_to(APPLET).as_posix(),
                 0o755 if source.suffix == '.sh' else 0o644)
    desktop = root / f'usr/share/applications/{APP_ID}.desktop'
    copy(ROOT / f'qt/{APP_ID}.desktop', root, f'/usr/share/applications/{APP_ID}.desktop')
    subprocess.run(['desktop-file-validate', str(desktop)], check=True)


def rpm(root, out, baseline, tmp):
    top = tmp / 'rpmbuild'
    for d in ('BUILD', 'BUILDROOT', 'RPMS', 'SOURCES', 'SPECS', 'SRPMS'):
        (top / d).mkdir(parents=True)
    filelist = '\n'.join('/' + str(p.relative_to(root)) for p in sorted(root.rglob('*')) if p.is_file())
    spec = top / 'SPECS/thinkhub.spec'
    spec.write_text(f'''Name: thinkhub-qt
Version: {VERSION}
Release: 1%{{?dist}}
Summary: Native Rust ThinkPad dashboard for Linux
License: MIT
URL: {URL}
Requires: polkit
Requires: qt6-declarative-imports
Requires: kf6-kirigami-imports
Recommends: kf6-breeze-icons
Recommends: fwupd
Obsoletes: thinkhub < 0.6.2
Obsoletes: thinkhub-gtk < 0.6.2
%description
Hardware monitoring, capability-aware controls and battery settings for ThinkPads.
First preview; controls depend on the kernel, firmware and model.
%prep
%build
%install
mkdir -p "%{{buildroot}}"
cp -a "{root}/." "%{{buildroot}}/"
%files
%defattr(-,root,root,-)
%dir /usr/libexec/thinkpad-dashboard
%dir /usr/share/doc/thinkhub
%dir /usr/share/licenses/thinkhub
{filelist}
''')
    subprocess.run(['rpmbuild', '--define', f'_topdir {top}', '--define', '_build_id_links none',
                    '--define', 'debug_package %{nil}', '-bb', str(spec)], check=True)
    artifacts = list((top / 'RPMS').rglob('*.rpm'))
    if len(artifacts) != 1:
        raise RuntimeError('Expected exactly one RPM')
    shutil.copyfile(artifacts[0], out / f'thinkhub-qt-{VERSION}-1.{baseline}.x86_64.rpm')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', required=True, choices=('fedora43', 'tumbleweed'))
    parser.add_argument('--qt-binary', type=Path, default=ROOT / 'dist/qt-build/thinkhub-qt')
    parser.add_argument('--output', type=Path, default=ROOT / 'dist')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='thinkhub-package-') as temporary:
        tmp = Path(temporary)
        root = tmp / 'root'
        root.mkdir()
        stage(root, args.qt_binary.resolve())
        rpm(root, out, args.baseline, tmp)


if __name__ == '__main__':
    main()
