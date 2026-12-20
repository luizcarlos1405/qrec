{
  description = "Qrec - quick screen and camera recorder for Linux (press R, talk, press R)";

  inputs = {
    # Pinned to the same revision as the dev machine's system so most of the
    # closure is already in the store.
    nixpkgs.url = "github:NixOS/nixpkgs/4c7870105e7f1fdf9c48688c8d7efc21abf0688a";
  };

  outputs =
    { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # gst-plugins-bad without the plugins that hang the registry scan: the
      # case line below is gst_plugins::DENIED (crates/qrec-shell/src/
      # gst_plugins.rs, whose test keeps the two equal), the plugins that
      # start GPU drivers or open render nodes while GStreamer lists its
      # plugins. nvcodec (CUDA) and qsv (oneVPL) probe every GPU inside
      # gst-plugin-scanner; on the dev machine the NVIDIA driver can wedge,
      # and then every gst::init() blocks forever. Of the six, the pinned
      # nixpkgs builds only nvcodec and qsv (nixpkgs' 1.28 adds hip); the
      # other names cost nothing and keep a newer nixpkgs filtered too.
      # Qrec encodes with VA-API on the Intel node instead
      # (docs/RECORDING.md).
      gstPluginsBadFiltered =
        pkgs:
        pkgs.runCommand "gst-plugins-bad-qrec-${pkgs.gst_all_1.gst-plugins-bad.version}" { } ''
          mkdir -p $out/lib/gstreamer-1.0
          for f in ${pkgs.gst_all_1.gst-plugins-bad}/lib/gstreamer-1.0/*; do
            case "$(basename "$f")" in
              libgsthip.so | libgstmsdk.so | libgstnvcodec.so | libgstqsv.so | libgstvaapi.so | libgstvulkan.so) ;;
              *) ln -s "$f" $out/lib/gstreamer-1.0/ ;;
            esac
          done
        '';

      # The dev shell's builds (CLAUDE.md's dev loop): mold links every
      # binary (the workspace has some 50 test binaries, each linking GTK
      # and GStreamer), added to the target's rustflags the environment
      # already has (a RUSTFLAGS of your own replaces them: Cargo then reads
      # no target rustflags); and sccache caches the dependencies' builds in
      # one cache for every worktree (the workspace's own crates build
      # incrementally, which sccache leaves to rustc). The package's build
      # uses neither.
      devBuildHook =
        pkgs:
        let
          rustflags = "CARGO_TARGET_${pkgs.stdenv.hostPlatform.rust.cargoEnvVarTarget}_RUSTFLAGS";
        in
        ''
          case " ''${${rustflags}:-} " in
            *" -C link-arg=-fuse-ld=mold "*) ;;
            *) export ${rustflags}="''${${rustflags}:+''${${rustflags}} }-C link-arg=-fuse-ld=mold" ;;
          esac
          export RUSTC_WRAPPER=sccache
          # sccache refuses to run under a CARGO_INCREMENTAL other than 0;
          # Cargo's dev profile builds the workspace incrementally anyway.
          case "''${CARGO_INCREMENTAL:-0}" in
            0) ;;
            *) unset CARGO_INCREMENTAL ;;
          esac
          export SCCACHE_DIR="''${SCCACHE_DIR:-''${XDG_CACHE_HOME:-$HOME/.cache}/sccache-qrec}"
          export SCCACHE_CACHE_SIZE="''${SCCACHE_CACHE_SIZE:-40G}"
        '';

      # gst-editing-services propagates the unfiltered gst-plugins-bad, so its
      # plugin dir is dropped from the search path again here.
      filterGstPluginPath = ''
        GST_PLUGIN_SYSTEM_PATH_1_0="$(printf '%s' "''${GST_PLUGIN_SYSTEM_PATH_1_0:-}" | tr ':' '\n' \
          | grep -v -E -- '-gst-plugins-bad-[0-9.]+/lib/gstreamer-1.0$' | paste -sd: -)"
        export GST_PLUGIN_SYSTEM_PATH_1_0
      '';

      gstPlugins =
        pkgs:
        (with pkgs.gst_all_1; [
          gstreamer
          gst-plugins-base
          gst-plugins-good # v4l2src, pulsesrc, matroskamux, flacenc, level
          gst-plugins-ugly # x264enc
          gst-plugins-rs # gtk4paintablesink
          gst-libav
          gst-editing-services
        ])
        ++ [ (gstPluginsBadFiltered pkgs) ]; # va (vah264enc), compositor

      # Libraries the Rust crates link against (via pkg-config).
      linkLibs =
        pkgs:
        (gstPlugins pkgs)
        ++ (with pkgs; [
          glib
          gtk4
          libadwaita
          dbus
          pipewire # pipewiresrc GStreamer plugin
          wayland
        ]);

      # Tools Qrec spawns at runtime.
      runtimeTools =
        pkgs: with pkgs; [
          ffmpeg-full
          wl-clipboard
          pulseaudio # pactl client only; the sound server is PipeWire
          v4l-utils
        ];

      # The fonts bundled with the GUI (SPEC §15.3, docs/GUI.md G§6.3): the
      # three variable fonts, found through $QREC_FONT_DIR in the dev shell
      # and <exe>/../share/qrec/fonts in the package, with their OFL texts
      # (vendored: the font packages don't install them).
      qrecFonts =
        pkgs:
        pkgs.runCommand "qrec-fonts" { } ''
          mkdir -p $out/share/qrec/fonts $out/share/licenses/qrec-fonts
          cp '${pkgs.fraunces}/share/fonts/truetype/Fraunces[SOFT,WONK,opsz,wght].ttf' \
             '${pkgs.atkinson-hyperlegible-next}/share/fonts/truetype/AtkinsonHyperlegibleNext[wght].ttf' \
             '${pkgs.jetbrains-mono}/share/fonts/truetype/JetBrainsMono[wght].ttf' \
             $out/share/qrec/fonts/
          cp ${./crates/qrec-gui/resources/fonts}/OFL-*.txt $out/share/licenses/qrec-fonts/
        '';

      # What the window needs at runtime besides GTK: icon themes (GTK's and
      # libadwaita's own icons; Qrec's are in its GResource) and the
      # GSettings schemas (wrapGAppsHook4 puts them on XDG_DATA_DIRS for the
      # package), and librsvg (SVG icons through gdk-pixbuf; rsvg-convert for
      # tests/art.rs in the dev shell).
      guiData =
        pkgs: with pkgs; [
          adwaita-icon-theme
          hicolor-icon-theme
          gsettings-desktop-schemas
          librsvg
        ];
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc
            cargo
            clippy
            rustfmt
            rust-analyzer
            cargo-insta
            cargo-nextest
            pkg-config
            wrapGAppsHook4
            # The GUI tests' nested compositor, screenshots and key presses
            # (docs/GUI.md G§8.4); glib-compile-resources comes with glib.
            sway
            grim
            wtype
            # The X11 tests' private server and its tools (G§8.4), pinned
            # here instead of taken from the host: Xvfb with a private
            # cookie (xauth), key presses and window geometry (xdotool),
            # clipboard checks (xclip) and window properties (xprop).
            # xrandr is for debugging a run's monitors by hand; the tests
            # set them up through RandR themselves.
            xvfb
            xauth
            xdotool
            xclip
            xprop
            xrandr
            # Faster dev builds (this shell only: the package builds as it
            # did): mold links, sccache keeps the dependencies' builds.
            mold
            sccache
          ];
          buildInputs = (linkLibs pkgs) ++ (runtimeTools pkgs) ++ (guiData pkgs);
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          shellHook = filterGstPluginPath + (devBuildHook pkgs) + ''
            # A registry of its own, so switching between this shell and the
            # system GStreamer doesn't trigger a full plugin rescan each time.
            export GST_REGISTRY_1_0="''${XDG_CACHE_HOME:-$HOME/.cache}/qrec-dev/gstreamer-registry.bin"
            # The lv2 plugin otherwise scans every LV2 plugin on the machine.
            export LV2_PATH="''${XDG_CACHE_HOME:-$HOME/.cache}/qrec-dev/no-lv2"
            # The va plugin initializes libva on every render node during the
            # registry scan. On hybrid Intel+NVIDIA machines that loads the
            # NVIDIA VA driver, which can hang. Pin libva to Intel's driver
            # when an Intel node exists (Qrec does the same at runtime).
            if [ -z "''${LIBVA_DRIVER_NAME:-}" ]; then
              for node in /sys/class/drm/renderD*; do
                if [ "$(cat "$node/device/vendor" 2>/dev/null)" = "0x8086" ]; then
                  export LIBVA_DRIVER_NAME=iHD
                  break
                fi
              done
            fi
            # The GUI's bundled fonts (the package installs them next to the
            # binary instead).
            export QREC_FONT_DIR=${qrecFonts pkgs}/share/qrec/fonts
            # The Mesa the GUI tests draw with (docs/GUI.md G§8.4): this
            # nixpkgs' own, on the glibc of the shell's sway, Xvfb and GTK.
            # The harness pins EGL and GBM to it, never NVIDIA's. Not NixOS's
            # /run/opengl-driver: once the system's nixpkgs is on a newer
            # glibc than this one, no process of this shell can load the
            # system's Mesa (Mesa 26.3.2 on glibc 2.44, against 2.42 here).
            export QREC_TEST_MESA=${pkgs.mesa}
            # GSettings schemas and icon themes, as wrapGAppsHook4 does for
            # the package.
            export XDG_DATA_DIRS="''${GSETTINGS_SCHEMAS_PATH:-}:${pkgs.adwaita-icon-theme}/share:${pkgs.hicolor-icon-theme}/share:''${XDG_DATA_DIRS:-}"
          '';
        };
      });

      packages = forAllSystems (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "qrec";
          version = "0.2.1";
          src = pkgs.lib.cleanSourceWith {
            src = ./.;
            filter =
              path: type:
              let
                base = baseNameOf path;
                relative = pkgs.lib.removePrefix (toString ./. + "/") (toString path);
              in
              !(builtins.elem base [ "target" "result" ".direnv" ".claude" ".github" "design" "tmp" "packaging" ])
              # Not part of the build, so editing them doesn't rebuild the
              # package: the docs, and the tests of every crate but the
              # core's (the sandbox runs only qrec-core's).
              && !(builtins.elem relative [
                "docs"
                "crates/qrec/tests"
                "crates/qrec-cli/tests"
                "crates/qrec-gui/tests"
                "crates/qrec-shell/tests"
              ])
              && !(type == "regular" && pkgs.lib.hasSuffix ".md" base);
          };
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = with pkgs; [
            pkg-config
            wrapGAppsHook4
            makeWrapper
            glib # glib-compile-resources (qrec-gui's build.rs)
            desktop-file-utils # desktop-file-validate
            appstream # appstreamcli validate (the metainfo)
          ];
          buildInputs = (linkLibs pkgs) ++ (guiData pkgs);
          # Integration tests need a session bus, devices and ffmpeg; run the
          # pure core tests only inside the sandbox.
          cargoTestFlags = [ "-p" "qrec-core" ];
          # Runs before wrapGAppsHook captures the plugin path.
          preBuild = filterGstPluginPath;
          # The GUI's fonts next to the binary (<exe>/../share/qrec/fonts)
          # and their licenses; the desktop entry, the hicolor icons and the
          # icons' license (G§6.4: data/install.sh; the app icon is the pen's,
          # its SVG and its own PNG renders in data/icons/).
          postInstall = ''
            mkdir -p $out/share
            cp -r ${qrecFonts pkgs}/share/qrec $out/share/
            cp -r ${qrecFonts pkgs}/share/licenses $out/share/
            # The copies keep the store's read-only modes: install.sh adds
            # share/licenses/qrec (Lucide's license) next to the fonts'.
            chmod -R u+w $out/share
            sh data/install.sh $out
            desktop-file-validate $out/share/applications/com.rsensato.qrec.desktop
            appstreamcli validate --no-net $out/share/metainfo/com.rsensato.qrec.metainfo.xml
          '';
          # The runtime tools, and the icon themes (GTK's and libadwaita's
          # own icons, the app icon's hicolor; Qrec's symbolic icons are in
          # its GResource, G§5.2): wrapGAppsHook4 puts the GSettings schemas
          # on XDG_DATA_DIRS but not the icon themes.
          preFixup = ''
            gappsWrapperArgs+=(--prefix PATH : ${pkgs.lib.makeBinPath (runtimeTools pkgs)})
            gappsWrapperArgs+=(--prefix XDG_DATA_DIRS : ${pkgs.adwaita-icon-theme}/share:${pkgs.hicolor-icon-theme}/share)
            # The package's GStreamer plugins only. wrapGAppsHook prefixes
            # the plugin path, so a session's own GST_PLUGIN_SYSTEM_PATH_1_0
            # (NixOS sets one for GNOME: an unfiltered gst-plugins-bad, whose
            # nvcodec and qsv can wedge the registry scan on an NVIDIA GPU)
            # and GST_PLUGIN_PATH_1_0 were scanned too: the wrapper sets the
            # first and unsets the second (WP10's code audit). It also
            # unsets GST_PLUGIN_PATH, which GStreamer scans when
            # GST_PLUGIN_PATH_1_0 is unset, as the AppImage's .env does
            # (packaging/appimage/build.sh). GST_PLUGIN_SYSTEM_PATH needs
            # nothing: GStreamer reads it only when the _1_0 one is unset.
            wrapped=()
            i=0
            while [ "$i" -lt "''${#gappsWrapperArgs[@]}" ]; do
              if [ "''${gappsWrapperArgs[$i]}" = --prefix ] \
                && [ "''${gappsWrapperArgs[$((i + 1))]}" = GST_PLUGIN_SYSTEM_PATH_1_0 ]; then
                wrapped+=(--set GST_PLUGIN_SYSTEM_PATH_1_0 "''${gappsWrapperArgs[$((i + 3))]}")
                i=$((i + 4))
              else
                wrapped+=("''${gappsWrapperArgs[$i]}")
                i=$((i + 1))
              fi
            done
            gappsWrapperArgs=("''${wrapped[@]}" --unset GST_PLUGIN_PATH_1_0 --unset GST_PLUGIN_PATH)
          '';
          meta = {
            description = "Quick screen and camera recorder with a built-in editor";
            homepage = "https://github.com/luizcarlos1405/qrec";
            license = pkgs.lib.licenses.gpl3Plus;
            mainProgram = "qrec";
            platforms = pkgs.lib.platforms.linux;
          };
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
