# Built by packaging/rpm.sh, which also makes the two sources.
Name:           dl120th
Version:        0.3.0
Release:        0
Summary:        Read and start the Voltcraft DL-120TH temperature and humidity logger
License:        MIT OR Apache-2.0
Source0:        %{name}-%{version}.tar.gz
Source1:        vendor.tar.zst
BuildRequires:  cargo-packaging
BuildRequires:  zstd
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
root.

%prep
%autosetup -a1

%build
%{cargo_build} --locked

%install
install -Dm755 target/release/%{name} %{buildroot}%{_bindir}/%{name}
install -Dm644 packaging/70-%{name}.rules %{buildroot}%{_udevrulesdir}/70-%{name}.rules
install -Dm644 packaging/%{name}.desktop %{buildroot}%{_datadir}/applications/%{name}.desktop
install -Dm644 packaging/%{name}.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg

%check
%{cargo_test} --locked

%files
%license LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.txt
%doc README.md
%{_bindir}/%{name}
%{_udevrulesdir}/70-%{name}.rules
%{_datadir}/applications/%{name}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg

%changelog
