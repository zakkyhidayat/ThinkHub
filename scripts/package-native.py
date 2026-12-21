#!/usr/bin/env python3
"""Package the built Qt app, backend and helper as an RPM. Run on the target distro, without hardware writes."""
import argparse
import gzip
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[1]
APP_ID = 'io.github.thinkhub.ThinkHub'
VERSION = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
URL = 'https://github.com/zakkyhidayat/ThinkHub-qt'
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
        if source.is_file() and source.relative_to(APPLET).parts[0] != 'po':
            copy(source, root, '/usr/share/plasma/plasmoids/org.thinkhub.tray/' + source.relative_to(APPLET).as_posix(),
                 0o755 if source.suffix == '.sh' else 0o644)
    # Applet translations: each PO file becomes the plasma_applet_<id> catalog for its language.
    with tempfile.TemporaryDirectory(prefix='thinkhub-mo-') as mo_dir:
        for po in sorted((APPLET / 'po').glob('*.po')):
            mo = Path(mo_dir) / f'{po.stem}.mo'
            subprocess.run(['msgfmt', '--check-format', '-o', str(mo), str(po)], check=True)
            copy(mo, root, f'/usr/share/locale/{po.stem}/LC_MESSAGES/plasma_applet_org.thinkhub.tray.mo')
    desktop = root / f'usr/share/applications/{APP_ID}.desktop'
    copy(ROOT / f'qt/{APP_ID}.desktop', root, f'/usr/share/applications/{APP_ID}.desktop')
    subprocess.run(['desktop-file-validate', str(desktop)], check=True)


# Runtime package names differ per distro; the build itself is the same.
# Each entry: (required packages, recommended icon theme). kf6-qqc2-desktop-style provides the
# org.kde.desktop QML module that the app's Kirigami/QQC2 controls import.
RPM_REQUIRES = {
    'tumbleweed': (('qt6-declarative-imports', 'kf6-kirigami-imports', 'kf6-qqc2-desktop-style'), 'kf6-breeze-icons'),
    'fedora44': (('qt6-qtdeclarative', 'kf6-kirigami', 'kf6-qqc2-desktop-style'), 'breeze-icon-theme'),
    'fedora45': (('qt6-qtdeclarative', 'kf6-kirigami', 'kf6-qqc2-desktop-style'), 'breeze-icon-theme'),
}
DEB_BASELINES = ('ubuntu2610', 'debian13')


def rpm(root, out, baseline, tmp):
    top = tmp / 'rpmbuild'
    for d in ('BUILD', 'BUILDROOT', 'RPMS', 'SOURCES', 'SPECS', 'SRPMS'):
        (top / d).mkdir(parents=True)
    filelist = '\n'.join('/' + str(p.relative_to(root)) for p in sorted(root.rglob('*')) if p.is_file())
    requires = RPM_REQUIRES[baseline]
    spec = top / 'SPECS/thinkhub.spec'
    spec.write_text(f'''Name: thinkhub-qt
Version: {VERSION}
Release: 1%{{?dist}}
Summary: Native Rust ThinkPad dashboard for Linux
License: MIT
URL: {URL}
Requires: polkit
{chr(10).join('Requires: ' + r for r in requires[0])}
Recommends: {requires[1]}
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


def deb(root, out, baseline):
    # dpkg-shlibdeps derives the shared-library dependencies from this distro's own libraries.
    metadata = root / 'DEBIAN'
    metadata.mkdir()
    with tempfile.TemporaryDirectory(prefix='thinkhub-shlibs-') as tmp:
        cwd = Path(tmp)
        (cwd / 'debian').mkdir()
        (cwd / 'debian/control').write_text('Source: thinkhub-qt\nSection: utils\nPriority: optional\n'
            'Maintainer: ThinkHub contributors\nStandards-Version: 4.6.2\n\n'
            'Package: thinkhub-qt\nArchitecture: any\nDescription: ThinkPad dashboard\n')
        binaries = [root / 'usr/bin/thinkhub-qt', root / 'usr/bin/thinkpad-dashboard',
                    root / 'usr/libexec/thinkpad-dashboard/thinkpad-dashboard-helper']
        args = ['dpkg-shlibdeps', '-O'] + ['-e' + str(p) for p in binaries]
        result = subprocess.check_output(args, cwd=cwd, text=True)
    shlibs = next(l.removeprefix('shlibs:Depends=') for l in result.splitlines()
                  if l.startswith('shlibs:Depends='))
    size = sum(p.stat().st_size for p in root.rglob('*') if p.is_file()) // 1024 + 1
    (metadata / 'control').write_text(f'Package: thinkhub-qt\nVersion: {VERSION}-1\nArchitecture: amd64\n'
        'Maintainer: ThinkHub contributors\n'
        f'Installed-Size: {size}\n'
        f'Depends: {shlibs}, polkitd | policykit-1, qml6-module-qtquick-controls, '
        'qml6-module-qtquick-layouts, qml6-module-qtquick-dialogs, qml6-module-qt-labs-settings, '
        'qml6-module-org-kde-kirigami, qml6-module-org-kde-desktop\n'
        'Recommends: fwupd\n'
        f'Section: utils\nPriority: optional\nHomepage: {URL}\n'
        'Description: ThinkPad dashboard for Linux (Qt)\n'
        ' Battery charge limits, charging mode, power profiles and BIOS settings for ThinkPads.\n'
        ' First preview; controls depend on the kernel, firmware and model.\n')
    subprocess.run(['dpkg-deb', '--root-owner-group', '--build', str(root),
                    str(out / f'thinkhub-qt_{VERSION}-1_{baseline}_amd64.deb')], check=True)


def arch(root, out):
    # Standard pacman package archive. Ownership is normalized even when built unprivileged.
    files = [p for p in root.rglob('*') if p.is_file()]
    (root / '.PKGINFO').write_text(f'pkgname = thinkhub-qt\npkgbase = thinkhub-qt\npkgver = {VERSION}-1\n'
        'pkgdesc = Native Rust ThinkPad dashboard for Linux (preview)\n'
        f'url = {URL}\nbuilddate = {int(os.environ.get("SOURCE_DATE_EPOCH", time.time()))}\n'
        'packager = ThinkHub contributors\n'
        f'size = {sum(p.stat().st_size for p in files)}\narch = x86_64\nlicense = MIT\n'
        'depend = qt6-base\ndepend = qt6-declarative\ndepend = kirigami\ndepend = breeze-icons\n'
        'depend = polkit\ndepend = glibc\ndepend = gcc-libs\ndepend = qqc2-desktop-style\n'
        'optdepend = fwupd: BIOS information and supported update preparation\n'
        'optdepend = systemd: busctl transport for power profiles\n')
    mtree = subprocess.check_output(['bsdtar', '--format=mtree', '--uid', '0', '--gid', '0',
        '--options=!all,use-set,type,uid,gid,mode,time,size,sha256,link',
        '-cf', '-', '-C', str(root), '.PKGINFO', 'usr'])
    (root / '.MTREE').write_bytes(gzip.compress(mtree, mtime=0))
    output = out / f'thinkhub-qt-{VERSION}-1-x86_64.pkg.tar.zst'
    subprocess.run(['bsdtar', '--uid', '0', '--gid', '0', '--uname', 'root', '--gname', 'root',
        '--zstd', '-cf', str(output), '-C', str(root), '.PKGINFO', '.MTREE', 'usr'], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', required=True, choices=sorted(RPM_REQUIRES) + ['arch', *DEB_BASELINES])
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
        if args.baseline == 'arch':
            arch(root, out)
        elif args.baseline in DEB_BASELINES:
            deb(root, out, args.baseline)
        else:
            rpm(root, out, args.baseline, tmp)


if __name__ == '__main__':
    main()
