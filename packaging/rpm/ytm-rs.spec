# UNTESTED here (no rpmbuild available). Built from an already compiled tree:
#   bin/build && rpmbuild -bb --build-in-place --define "_topdir $PWD/build/rpm" packaging/rpm/ytm-rs.spec
# Every subpackage is staged through bin/install with DESTDIR, as in the per-user installer.
Name:           ytm-rs
Version:        0.1.0
Release:        1%{?dist}
Summary:        YouTube Music terminal client and background daemon for Linux desktops
License:        MIT
URL:            https://github.com/jeansbitencourt/ytm-rs
Requires:       mpv
Requires:       yt-dlp
Requires:       dbus-common
Recommends:     deno

%description
Fast Rust/Ratatui YouTube Music client with a background daemon (MPV + yt-dlp), MPRIS2 and a
private D-Bus API. Desktop integrations are optional subpackages.

%package waybar
Summary:        YTM-RS module for Waybar
Requires:       %{name} = %{version}-%{release}
%description waybar
Module and CSS for Waybar.

%package gnome
Summary:        YTM-RS GNOME Shell extension (experimental)
Requires:       %{name} = %{version}-%{release}
Requires:       gnome-shell
%description gnome
GNOME Shell extension. Experimental: GNOME Shell 50 is declared in metadata by the owner's
decision and is untested. GNOME Shell 51 was tested on Ubuntu 26.10 with a test ZIP; the owner
also ran ./bin/install --desktop gnome --activate with 51 in metadata without error. Session
behavior was validated through the test ZIP.

%package kde
Summary:        YTM-RS KDE Plasma 6 widget (experimental)
Requires:       %{name} = %{version}-%{release}
Requires:       plasma-workspace
%description kde
Plasma 6 widget. Experimental: not yet validated on a real Plasma session.

%package omarchy
Summary:        YTM-RS Omarchy bar widget files
Requires:       %{name} = %{version}-%{release}
%description omarchy
Omarchy bar widget files (installed under /usr/share/ytm-rs/omarchy).

%prep
# built in place

%build
./bin/build

%install
export YTM_BUILT_BINARY="$PWD/build/ytm-rs"
DESTDIR=%{buildroot} ./bin/install --skip-build --non-interactive --prefix /usr --desktop none
for d in waybar gnome kde omarchy; do
  DESTDIR=%{buildroot} ./bin/install --skip-build --non-interactive --no-core --prefix /usr --desktop "$d"
done
install -Dm644 LICENSE %{buildroot}%{_licensedir}/%{name}/LICENSE

%files
%license %{_licensedir}/%{name}/LICENSE
/usr/bin/ytm-rs
/usr/share/applications/ytm-rs.desktop
/usr/share/icons/hicolor/scalable/apps/ytm-rs.svg

%files waybar
/usr/share/ytm-rs/waybar

%files gnome
/usr/share/gnome-shell/extensions/ytm-rs@jeansbitencourt.github.io

%files kde
/usr/share/plasma/plasmoids/io.github.jeansbitencourt.ytmrs

%files omarchy
/usr/share/ytm-rs/omarchy
