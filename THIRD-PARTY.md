# Third-party notices

Qrec's own code is under the GNU GPL, version 3 or later (`LICENSE`), but
for the AUR packages' recipes and scripts in `packaging/aur/`, which are
under the 0BSD license (`packaging/aur/LICENSE`), as the AUR asks. These
parts come from others, under their own licenses, and ship with every package:

| What | Where | License |
| --- | --- | --- |
| Lucide icons (the GUI's symbolic icons) | `crates/qrec-gui/resources/icons/`, built into the binary | ISC, and MIT for the icons derived from Feather: `crates/qrec-gui/resources/icons/LICENSE-lucide.txt`, which names them; installed as `share/licenses/qrec/LICENSE-lucide.txt` |
| Fraunces, Atkinson Hyperlegible Next and JetBrains Mono (the GUI's fonts) | `data/fonts/`, installed in `share/qrec/fonts/` | SIL Open Font License 1.1; their texts (`data/fonts/OFL-*.txt`) are installed in `share/licenses/qrec-fonts/` |

`data/install.sh` installs the fonts and five license texts: Qrec's
`LICENSE`, `LICENSE-lucide.txt` and the fonts' three `OFL-*.txt`. A package's
license metadata therefore reads `GPL-3.0-or-later AND OFL-1.1 AND ISC AND
MIT`: the AppStream metainfo's `project_license` and the Nix package's
`meta.license`. The .deb keeps these texts, Qrec's among them, in
`/usr/share/doc/qrec/copyright` instead of `share/licenses`, as Debian does
(`packaging/deb/debian/copyright`, where MIT is called Expat), and the AUR
packages all five in `/usr/share/licenses/<package>/` (`qrec/`,
`qrec-git/`), where Arch keeps a package's; their PKGBUILDs' `license`
arrays name the same four.

Qrec links GTK 4, libadwaita, GStreamer, GES, GLib and their dependencies,
which are under the LGPL-2.1-or-later or similar licenses, and it runs
`ffmpeg` and `ffprobe` as separate programs. The Nix flake, the AUR packages
and the .deb take these from the distribution. The AppImage bundles them,
together with ffmpeg, x264 and GStreamer's x264enc, which are under the
GPL-2.0-or-later; its README (`packaging/appimage/README.md`) lists what it
bundles, at which versions, and where their sources are.

Qrec is built from the Rust crates in `Cargo.lock` (298 from crates.io in
December 2026), each under its own license, which its `Cargo.toml` names:
MIT or Apache-2.0 for most, and ISC, MPL-2.0, CC0-1.0, Unicode-3.0 or the
Unlicense for a few (`cargo metadata` lists them). Those the binary needs
on Linux are compiled into it. A release's source tarball,
`qrec-<version>-vendored.tar.xz`, holds them all in `vendor/`, each crate
with the license texts its package carries (`packaging/README.md`). No
binary package installs these crates' notices yet, neither the AppImage,
the Nix package, the .deb nor the AUR packages: the source tarball is the
one place that has them.

## Font sources

The fonts in `data/fonts/` are upstream's variable fonts, unmodified, and
the only copy every package installs; the AppImage has shipped these bytes
since 0.1.0. `data/fonts/SHA256SUMS` holds their sha256s (`cd data/fonts &&
sha256sum -c SHA256SUMS`). Each comes from the archive below, whose sha256
was checked on 2026-12-19:

- **Fraunces** 1.000, from the release archive
  <https://github.com/undercasetype/Fraunces/releases/download/1.000/UnderCaseType_Fraunces_1.000.zip>
  (sha256 `8d8b81dfaeb89433f5c908e1d8d0a4b202bd627bd80d4cd5ff56f311fdcad19f`),
  its file
  `UnderCaseType_Fraunces_1.000/Fonts - Desktop/Fraunces[SOFT,WONK,opsz,wght].ttf`.
  The repository's own `fonts/Fraunces[SOFT,WONK,opsz,wght].ttf` at that
  tag is another build (sha256 `af851943…f48780`).
- **Atkinson Hyperlegible Next** 2.001, from commit
  `7925f50f649b3813257faf2f4c0b381011f434f1` of its repository (the one
  nixpkgs packages): `fonts/variable/AtkinsonHyperlegibleNext[wght].ttf`,
  the same file in GitHub's archive of that commit
  <https://github.com/googlefonts/atkinson-hyperlegible-next/archive/7925f50f649b3813257faf2f4c0b381011f434f1.tar.gz>
  (sha256 `4b455dcf5ce2d6261df7caf6f4d035c893b446f14269106a07bc03c204368626`;
  GitHub makes that archive on request, so its bytes may change).
- **JetBrains Mono** 2.304, from the release archive
  <https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip>
  (sha256 `6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf`),
  its file `fonts/variable/JetBrainsMono[wght].ttf`, the same as the
  repository's at tag `v2.304`. nixpkgs builds 2.304 from its sources into
  another file.
