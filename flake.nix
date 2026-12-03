{
  description = "Flydigi Vader 4 Pro onboard memory configurator (CLI + GUI)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      guiLibs = with pkgs; [
        libGL
        libxkbcommon
        wayland
        xorg.libX11
        xorg.libXcursor
        xorg.libXi
        xorg.libXrandr
      ];
      vader4ctlPkg = pkgs.rustPlatform.buildRustPackage {
        pname = "vader4ctl";
        version = "0.1.0";
        src = ./.;

        cargoLock = {
          lockFile = ./Cargo.lock;
        };

        nativeBuildInputs = with pkgs; [
          pkg-config
          makeWrapper
        ];

        buildInputs = with pkgs; [
          libusb1
          systemd
          hidapi
        ] ++ guiLibs;

        postInstall = ''
          install -Dm644 udev/99-flydigi-vader4.rules \
            "$out/lib/udev/rules.d/99-flydigi-vader4.rules"

          mkdir -p "$out/share/applications"
          cat > "$out/share/applications/vader4-gui.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Vader 4 Pro Configurator
Comment=Configure Flydigi Vader 4 Pro onboard memory over wired USB
Exec=vader4-gui
Icon=input-gaming
Terminal=false
Categories=Settings;HardwareSettings;Utility;
EOF

          wrapProgram "$out/bin/vader4-gui" \
            --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath guiLibs}"
        '';

        meta = with pkgs.lib; {
          description = "Flydigi Vader 4 Pro onboard memory configurator (CLI + GUI)";
          license = licenses.mit;
          platforms = [ "x86_64-linux" ];
          mainProgram = "vader4ctl";
        };
      };
    in
    {
      packages.${system} = {
        default = vader4ctlPkg;
        vader4ctl = vader4ctlPkg;
      };

      apps.${system} = {
        default = {
          type = "app";
          program = "${vader4ctlPkg}/bin/vader4-gui";
        };
        vader4ctl = {
          type = "app";
          program = "${vader4ctlPkg}/bin/vader4ctl";
        };
      };
    };
}
