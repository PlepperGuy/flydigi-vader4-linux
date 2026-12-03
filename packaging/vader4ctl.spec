%global debug_package %{nil}

Name:           vader4ctl
Version:        %{pkg_version}
Release:        1%{?dist}
Summary:        Flydigi Vader 4 Pro wired USB onboard memory configurator (CLI + GUI)
License:        MIT
URL:            https://github.com/PlepperGuy/flydigi-vader4-linux
Requires:       libusbx
Requires:       systemd-libs
Recommends:     libglvnd-glx
Recommends:     libxkbcommon
Recommends:     libxkbcommon-x11
Recommends:     wayland-libs-client

%description
Linux-first wired USB onboard memory configurator (CLI + GUI) for the Flydigi
Vader 4 Pro. Reads and writes all 4 onboard flash slots, curves, macros,
gyro-to-stick, RGB lighting, and global hardware settings.

%install
rm -rf %{buildroot}
install -Dm755 %{src_dir}/target/release/vader4ctl %{buildroot}%{_bindir}/vader4ctl
install -Dm755 %{src_dir}/target/release/vader4-gui %{buildroot}%{_bindir}/vader4-gui
install -Dm644 %{src_dir}/udev/99-flydigi-vader4.rules %{buildroot}/usr/lib/udev/rules.d/99-flydigi-vader4.rules
install -Dm644 %{src_dir}/packaging/vader4-gui.desktop %{buildroot}%{_datadir}/applications/vader4-gui.desktop
install -Dm644 %{src_dir}/packaging/vader4-gui.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/vader4-gui.svg
install -Dm644 %{src_dir}/README.md %{buildroot}%{_docdir}/%{name}/README.md
install -Dm644 %{src_dir}/LICENSE %{buildroot}%{_licensedir}/%{name}/LICENSE

%post
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules >/dev/null 2>&1 || :
  udevadm trigger >/dev/null 2>&1 || :
fi

%postun
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules >/dev/null 2>&1 || :
fi

%files
%license %{_licensedir}/%{name}/LICENSE
%doc %{_docdir}/%{name}/README.md
%{_bindir}/vader4ctl
%{_bindir}/vader4-gui
/usr/lib/udev/rules.d/99-flydigi-vader4.rules
%{_datadir}/applications/vader4-gui.desktop
%{_datadir}/icons/hicolor/scalable/apps/vader4-gui.svg
