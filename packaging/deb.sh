#!/bin/sh
# Build the Debian package of the last commit, and an archive of the same files for other
# distributions, in a Debian 12 container (Docker): what is built there also runs on
# everything newer. Result: target/deb/
set -eu
cd "$(dirname "$0")/.."
n=open-dl120th
v=$(git show HEAD:Cargo.toml | sed -n 's/^version = "\(.*\)"$/\1/p')
[ -z "$(git status --porcelain)" ] || echo "note: uncommitted changes are not in the package" >&2
mkdir -p target/deb
git archive -o target/deb/source.tar HEAD
docker run --rm -v "$PWD/target/deb:/out" rust:1-bookworm sh -euc "
    trap 'chown -R $(id -u):$(id -g) /out' EXIT
    mkdir -p /src/debian /pkg/DEBIAN && cd /src && tar -xf /out/source.tar
    cargo test --locked --release
    cargo build --locked --release
    install -Dsm755 target/release/dl120th -t /pkg/usr/bin
    install -Dm644 packaging/70-dl120th.rules -t /pkg/usr/lib/udev/rules.d
    install -Dm644 packaging/dl120th.desktop -t /pkg/usr/share/applications
    install -Dm644 packaging/dl120th.svg -t /pkg/usr/share/icons/hicolor/scalable/apps
    install -Dm644 README.md THIRD-PARTY-LICENSES.txt -t /pkg/usr/share/doc/$n
    { echo 'open-dl120th is licensed under MIT OR Apache-2.0, at your option.'
      echo 'The crates it is built from: THIRD-PARTY-LICENSES.txt'
      for text in LICENSE-MIT LICENSE-APACHE; do echo; cat \$text; done
    } > /pkg/usr/share/doc/$n/copyright
    # without directories, or unpacking would change the owner and mode of those in /usr/local
    (cd /pkg/usr && find . -type f -printf '%P\n' | sort |
        tar -czf /out/$n-$v-linux-x86_64.tar.gz --owner=0 --group=0 -T -)
    touch debian/control # dpkg-shlibdeps insists on one
    depends=\$(dpkg-shlibdeps -O /pkg/usr/bin/dl120th)
    # Recommends: the libraries the window loads when it opens (X11, Wayland, OpenGL), which the
    # command line does without; the window works without the rest, with a plainer font, a folder
    # in the home instead of the documents folder, and without opening LibreOffice
    cat > /pkg/DEBIAN/control <<END
Package: $n
Version: $v
Architecture: amd64
Maintainer: inventory69 <50034034+inventory69@users.noreply.github.com>
Section: utils
Priority: optional
Homepage: https://github.com/inventory69/open-dl120th
Installed-Size: \$(du -sk /pkg/usr | cut -f1)
Depends: \${depends#shlibs:Depends=}
Recommends: libegl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, fontconfig, xdg-user-dirs, xdg-utils
Suggests: fonts-noto-core, libreoffice-calc
Description: Read and start the Voltcraft DL-120TH temperature and humidity logger
 A window and a command line for the Voltcraft DL-120TH USB data logger: read
 the readings into CSV files, start a new measurement and look at temperature
 and humidity as charts. A udev rule lets the logged-in user use the logger
 without root. The command is dl120th.
END
    dpkg-deb --root-owner-group --build /pkg /out"
ls "target/deb/${n}_${v}_amd64.deb" "target/deb/$n-$v-linux-x86_64.tar.gz"
