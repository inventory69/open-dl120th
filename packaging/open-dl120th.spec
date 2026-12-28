# Built by packaging/rpm.sh, which also makes the two sources.
Name:           open-dl120th
Version:        0.4.1
Release:        0
Summary:        Read and start the Voltcraft DL-120TH temperature and humidity logger
License:        MIT OR Apache-2.0
URL:            https://github.com/inventory69/open-dl120th
Source0:        %{name}-%{version}.tar.gz
Source1:        vendor.tar.zst
BuildRequires:  cargo-packaging
BuildRequires:  zstd
# the package was called dl120th up to 0.3.0
Provides:       dl120th = %{version}
Obsoletes:      dl120th < %{version}
# the libraries the window loads when it opens (X11, Wayland, OpenGL), which the command
# line does without; by file, because Fedora and openSUSE name the packages differently
Recommends:     libEGL.so.1()(64bit)
Recommends:     libX11-xcb.so.1()(64bit)
Recommends:     libX11.so.6()(64bit)
Recommends:     libXcursor.so.1()(64bit)
Recommends:     libXi.so.6()(64bit)
Recommends:     libwayland-client.so.0()(64bit)
Recommends:     libwayland-egl.so.1()(64bit)
Recommends:     libxkbcommon-x11.so.0()(64bit)
Recommends:     libxkbcommon.so.0()(64bit)
# the window works without them, with a plainer font, a folder in the home instead of
# the documents folder, and without "open in LibreOffice"
Recommends:     fontconfig
Recommends:     libreoffice-calc
Recommends:     xdg-user-dirs
Recommends:     xdg-utils

%description
A window and a command line for the Voltcraft DL-120TH USB data logger: read the
readings into CSV files, start a new measurement and look at temperature and
humidity as charts. A udev rule lets the logged-in user use the logger without
root. The command is dl120th.

%prep
%autosetup -a1

%build
%{cargo_build} --locked

%install
install -Dm755 target/release/dl120th %{buildroot}%{_bindir}/dl120th
install -Dm644 packaging/70-dl120th.rules %{buildroot}%{_udevrulesdir}/70-dl120th.rules
install -Dm644 packaging/dl120th.desktop %{buildroot}%{_datadir}/applications/dl120th.desktop
install -Dm644 packaging/dl120th.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/dl120th.svg

%check
%{cargo_test} --locked

%files
%license LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.txt
%doc README.md
%{_bindir}/dl120th
%{_udevrulesdir}/70-dl120th.rules
%{_datadir}/applications/dl120th.desktop
%{_datadir}/icons/hicolor/scalable/apps/dl120th.svg

%changelog
