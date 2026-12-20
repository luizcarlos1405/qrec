//! The desktop entry, the icons, the fonts and the licenses the package
//! installs (docs/GUI.md G§6.4, `data/`). The entry and the icon are named
//! after the app id (SPEC's App ID row): the compositor finds the entry
//! from the window's Wayland `app_id`. `data/install.sh` installs the pen's
//! app icon (`ptPs6`): the scalable SVG and the pen's own hicolor PNGs in
//! `data/icons/`, which `tests/art.rs` writes from the export; the symbolic
//! icon is the REC glyph. The GUI's fonts are `data/fonts/` (fonts.rs's
//! `FILES`, with `SHA256SUMS` and their OFL texts; THIRD-PARTY.md says where
//! each comes from), the one copy every package installs through
//! `install.sh`. The package's build also runs `desktop-file-validate` on
//! the entry and `appstreamcli validate` on the AppStream metainfo
//! (`flake.nix`); `install.sh` installs both, and the license texts.
//! README's "From source on Arch, Debian testing or Ubuntu 26.04" installs
//! the package lists in `packaging/distros/`, each as it is there, and what
//! the doctor tells those distributions to install is in their run lists.
//! The .deb (`packaging/deb/debian`) asks for the apt run list's packages
//! and builds with the apt build list's, and its DEP-5 copyright file gives
//! each file the license the metadata names (packaging/aur/'s 0BSD), with
//! the repository's texts.
//! The AUR's `qrec` (`packaging/aur/qrec/PKGBUILD`) builds the release's
//! vendored source tarball at the workspace's version, asks for the Arch
//! run list's packages and builds with the Arch build list's; its
//! `qrec-git` builds main with the same recipe.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use qrec_core::hash::sha256_hex;
use qrec_core::platform::{
    Desktop, DistroFamily, HostPlatform, Need, Sandbox, SessionType, install_hint,
};
use qrec_gui::app::APP_ID;
use qrec_gui::theme::fonts::FILES;
use qrec_shell::testkit::{ToolOutput, run_tool};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The entry's `key=value` lines, in order (after its `[Desktop Entry]`
/// header).
fn entry() -> Vec<(String, String)> {
    let path = repo().join(format!("data/{APP_ID}.desktop"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("[Desktop Entry]"));
    lines
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (key, value) = l
                .split_once('=')
                .unwrap_or_else(|| panic!("not key=value: {l}"));
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

#[test]
fn the_desktop_entry_names_the_app() {
    let entry = entry();
    let get = |key: &str| {
        let found: Vec<&str> = entry
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect();
        assert!(found.len() <= 1, "{key} twice");
        found.first().copied()
    };
    assert_eq!(get("Type"), Some("Application"));
    assert_eq!(get("Name"), Some("Qrec"));
    assert_eq!(get("Exec"), Some("qrec"), "G§9 R18: no folder argument yet");
    assert_eq!(
        get("Icon"),
        Some(APP_ID),
        "the icon is named after the app id"
    );
    assert_eq!(
        get("StartupWMClass"),
        Some(APP_ID),
        "the GTK application id"
    );
    assert_eq!(get("Terminal"), Some("false"));
    assert_eq!(get("Categories"), Some("AudioVideo;Video;Recorder;"));
    for (key, value) in &entry {
        assert!(!value.trim().is_empty(), "{key} is empty");
    }
}

/// The licenses of what the package holds (THIRD-PARTY.md), each with
/// nixpkgs' name for it (`lib.licenses.<name>.spdxId`): Qrec's code (the
/// workspace's), the GUI's fonts, and Lucide's icons, MIT for those derived
/// from Feather.
const LICENSES: [(&str, &str); 4] = [
    ("GPL-3.0-or-later", "gpl3Plus"),
    ("OFL-1.1", "ofl"),
    ("ISC", "isc"),
    ("MIT", "mit"),
];

/// The AppStream metainfo (software centers, the AppImage) is the app id's,
/// launches its desktop entry and states the licenses of what ships.
#[test]
fn the_metainfo_names_the_app() {
    let path = repo().join(format!("data/{APP_ID}.metainfo.xml"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let spdx: Vec<&str> = LICENSES.iter().map(|(spdx, _)| *spdx).collect();
    for wanted in [
        format!("<id>{APP_ID}</id>"),
        format!("<launchable type=\"desktop-id\">{APP_ID}.desktop</launchable>"),
        format!("<project_license>{}</project_license>", spdx.join(" AND ")),
        "<binary>qrec</binary>".to_owned(),
    ] {
        assert!(text.contains(&wanted), "{}: no {wanted}", path.display());
    }
}

/// The packages name the same licenses: Qrec's is the workspace's (the
/// crates' `license`), and the Nix package's `meta.license` lists the
/// metainfo's, in their order, however the list is laid out (`nix fmt`
/// puts each name on a line of its own).
#[test]
fn the_packages_name_the_same_licenses() {
    let cargo = fs::read_to_string(repo().join("Cargo.toml")).expect("the workspace manifest");
    let qrec = format!("license = \"{}\"", LICENSES[0].0);
    assert!(cargo.contains(&qrec), "the workspace's license: {qrec}");
    let flake = fs::read_to_string(repo().join("flake.nix")).expect("flake.nix");
    let nix: Vec<&str> = LICENSES.iter().map(|(_, nix)| *nix).collect();
    let meta = "license = with pkgs.lib.licenses;";
    let wanted = format!("{meta} [ {} ];", nix.join(" "));
    let starts: Vec<&str> = flake.split(meta).skip(1).collect();
    let [after] = starts.as_slice() else {
        panic!("flake.nix has one `{meta}`, the package's: {wanted}");
    };
    // The names between the brackets, `#` comments left out.
    let listed: Option<Vec<&str>> = after
        .trim_start()
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .map(|(list, _)| {
            list.lines()
                .map(|line| line.split_once('#').map_or(line, |(names, _)| names))
                .flat_map(str::split_whitespace)
                .collect()
        });
    assert_eq!(listed, Some(nix), "flake.nix's meta.license: {wanted}");
}

/// The family in a font file's name (`Fraunces[…].ttf`: `Fraunces`), which
/// names its OFL text (`OFL-Fraunces.txt`).
fn family(file: &str) -> &str {
    file.split_once('[').map_or(file, |(family, _)| family)
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| {
            entry
                .expect("a folder entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// fonts.rs's [`FILES`], sorted.
fn font_files() -> Vec<String> {
    let mut files: Vec<String> = FILES.iter().map(|file| (*file).to_owned()).collect();
    files.sort();
    files
}

/// data/fonts holds the files the GUI loads (fonts.rs's `FILES`), each the
/// upstream file whose sha256 `SHA256SUMS` gives (THIRD-PARTY.md), their OFL
/// texts, each starting with its font's copyright line, and nothing else.
#[test]
fn data_fonts_are_the_guis_files_with_their_hashes() {
    let dir = repo().join("data/fonts");
    let ofl = FILES.iter().map(|file| format!("OFL-{}.txt", family(file)));
    let mut wanted: Vec<String> = font_files()
        .into_iter()
        .chain(ofl)
        .chain(["SHA256SUMS".to_owned()])
        .collect();
    wanted.sort();
    assert_eq!(names(&dir), wanted);

    // sha256sum's format, `<sha256>  <file>`: `sha256sum -c` checks it.
    let sums = fs::read_to_string(dir.join("SHA256SUMS")).expect("SHA256SUMS");
    let listed: Vec<(&str, &str)> = sums
        .lines()
        .map(|line| {
            line.split_once("  ")
                .filter(|(sum, _)| {
                    sum.len() == 64
                        && sum
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
                .unwrap_or_else(|| panic!("not `<sha256>  <file>`: {line:?}"))
        })
        .collect();
    let mut files: Vec<String> = listed.iter().map(|(_, file)| (*file).to_owned()).collect();
    files.sort();
    assert_eq!(files, font_files(), "each font once:\n{sums}");
    for (sum, file) in listed {
        let bytes = fs::read(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(
            sum,
            sha256_hex(&bytes),
            "{file} isn't the file SHA256SUMS names"
        );
    }

    // Each font's OFL text starts with that font's copyright notice, which
    // the OFL asks to go with it: its first line names the family the file
    // name does (`OFL-JetBrainsMono.txt`: "… The JetBrains Mono Project
    // Authors …"), so another family's text doesn't pass for it.
    for file in FILES {
        let family = family(file);
        let text = format!("OFL-{family}.txt");
        let license = fs::read_to_string(dir.join(&text)).unwrap_or_else(|e| panic!("{text}: {e}"));
        let first = license.lines().next().unwrap_or_default();
        let squeezed: String = first.split_whitespace().collect();
        assert!(
            first.starts_with("Copyright ")
                && squeezed.contains(family)
                && license.contains("SIL Open Font License, Version 1.1"),
            "{text}: {family}'s copyright line, then the OFL 1.1; its first line is {first:?}"
        );
    }
}

/// `sh data/install.sh <prefix> <args…>`.
fn install_sh(prefix: &Path, args: &[&str]) -> ToolOutput {
    run_tool(
        Command::new("sh")
            .arg(repo().join("data/install.sh"))
            .arg(prefix)
            .args(args),
        Duration::from_secs(60),
    )
}

/// Installed files by name, each with its source.
type Copies = Vec<(String, PathBuf)>;

/// The license texts install.sh installs: Qrec's and Lucide's, then the
/// fonts' OFL texts.
fn license_texts() -> (Copies, Copies) {
    let root = repo();
    let qrec = vec![
        ("LICENSE".to_owned(), root.join("LICENSE")),
        (
            "LICENSE-lucide.txt".to_owned(),
            root.join("crates/qrec-gui/resources/icons/LICENSE-lucide.txt"),
        ),
    ];
    let fonts = FILES
        .iter()
        .map(|file| {
            let text = format!("OFL-{}.txt", family(file));
            let source = root.join("data/fonts").join(&text);
            (text, source)
        })
        .collect();
    (qrec, fonts)
}

/// `dir` holds exactly `files`, each byte for byte its source.
fn assert_copies(dir: &Path, files: &[(String, PathBuf)]) {
    let mut wanted: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    wanted.sort();
    assert_eq!(names(dir), wanted, "{}", dir.display());
    for (name, source) in files {
        let copy = dir.join(name);
        let bytes = fs::read(&copy).unwrap_or_else(|e| panic!("{}: {e}", copy.display()));
        let wanted = fs::read(source).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
        assert!(
            bytes == wanted,
            "{} isn't {}",
            copy.display(),
            source.display()
        );
    }
}

/// install.sh puts the fonts where the GUI looks (<prefix>/share/qrec/fonts,
/// beside <prefix>/bin), byte for byte data/fonts', and the license texts in
/// share/licenses: Qrec's and Lucide's in qrec/, the fonts' OFL texts in
/// qrec-fonts/. The prefix has a space and glob characters, as the fonts'
/// names do.
#[test]
fn install_sh_installs_the_fonts_and_the_licenses() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let prefix = temp.path().join("a b[1]");
    let out = install_sh(&prefix, &[]);
    assert!(out.status.success(), "install.sh: {}", out.stderr);

    let fonts: Copies = FILES
        .iter()
        .map(|file| ((*file).to_owned(), repo().join("data/fonts").join(file)))
        .collect();
    assert_copies(&prefix.join("share/qrec/fonts"), &fonts);
    let licenses = prefix.join("share/licenses");
    assert_eq!(names(&licenses), ["qrec", "qrec-fonts"]);
    let (qrec, font_licenses) = license_texts();
    assert_copies(&licenses.join("qrec"), &qrec);
    assert_copies(&licenses.join("qrec-fonts"), &font_licenses);
}

/// With a license folder name (Flatpak's share/licenses/<app-id>),
/// install.sh puts every license text in that folder, and makes neither
/// qrec/ nor qrec-fonts/; the fonts stay where the GUI looks. A name that
/// isn't one folder, or one argument too many, is refused before anything
/// is installed.
#[test]
fn install_sh_puts_every_license_in_the_folder_it_is_given() {
    let temp = tempfile::tempdir().expect("a temp folder");
    let prefix = temp.path().join("app");
    let out = install_sh(&prefix, &[APP_ID]);
    assert!(out.status.success(), "install.sh: {}", out.stderr);
    let licenses = prefix.join("share/licenses");
    assert_eq!(names(&licenses), [APP_ID]);
    let (qrec, fonts) = license_texts();
    assert_copies(&licenses.join(APP_ID), &[qrec, fonts].concat());
    assert_eq!(names(&prefix.join("share/qrec/fonts")), font_files());

    for args in [&[""][..], &["."], &[".."], &["a/b"], &[APP_ID, "more"]] {
        let refused = temp.path().join("refused");
        let out = install_sh(&refused, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", out.stderr);
        assert!(!refused.exists(), "{args:?}: nothing installed");
    }
}

/// A PNG's width and height (its IHDR).
fn png_size(file: &Path) -> (u32, u32) {
    let bytes = fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    assert!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 24 && &bytes[12..16] == b"IHDR",
        "{} isn't a PNG",
        file.display()
    );
    let be =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    (be(16), be(20))
}

/// The RGBA pixel at (`x`, `y`) of a PNG (ffmpeg).
fn pixel(png: &Path, x: u32, y: u32) -> [u8; 4] {
    let out = run_tool(
        Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(png)
            .args([
                "-vf",
                &format!("crop=1:1:{x}:{y}"),
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "-",
            ]),
        Duration::from_secs(30),
    );
    assert_eq!(
        out.stdout.len(),
        4,
        "a pixel of {}: {}",
        png.display(),
        out.stderr
    );
    [out.stdout[0], out.stdout[1], out.stdout[2], out.stdout[3]]
}

/// The hicolor sizes the package installs: the pen's renders.
const SIZES: [u32; 7] = [16, 32, 48, 64, 128, 256, 512];

#[test]
fn install_sh_installs_the_pens_app_icon() {
    let prefix = tempfile::tempdir().expect("a prefix");
    let out = run_tool(
        Command::new("sh")
            .arg(repo().join("data/install.sh"))
            .arg(prefix.path()),
        Duration::from_secs(60),
    );
    assert!(out.status.success(), "install.sh: {}", out.stderr);
    let share = prefix.path().join("share");

    let entry = share.join(format!("applications/{APP_ID}.desktop"));
    assert_eq!(
        fs::read(&entry).expect("the installed entry"),
        fs::read(repo().join(format!("data/{APP_ID}.desktop"))).expect("the entry")
    );

    let icons = share.join("icons/hicolor");
    let data = repo().join("data/icons/hicolor");
    let svg = fs::read_to_string(icons.join(format!("scalable/apps/{APP_ID}.svg")))
        .expect("the scalable icon");
    assert_eq!(
        svg,
        fs::read_to_string(data.join(format!("scalable/apps/{APP_ID}.svg"))).expect("the art"),
        "the pen's app icon (tests/art.rs writes it)"
    );
    assert!(
        svg.starts_with("<?xml") && svg.contains("viewBox=\"0 0 128 128\"") && !svg.contains("{{"),
        "a 128 px SVG with its own colors:\n{svg}"
    );
    for size in SIZES {
        let at = format!("{size}x{size}/apps/{APP_ID}.png");
        let png = icons.join(&at);
        assert_eq!(png_size(&png), (size, size), "{}", png.display());
        assert_eq!(
            fs::read(&png).expect("the PNG"),
            fs::read(data.join(&at)).expect("the pen's PNG"),
            "{at}: the pen's render"
        );
    }
    // The 128 px icon: the bulb's middle is the pen's onion gold, its
    // corner transparent.
    let png = icons.join(format!("128x128/apps/{APP_ID}.png"));
    let [r, g, b, a] = pixel(&png, 64, 80);
    assert!(
        a == 255 && r > 200 && g > 150 && b < 140,
        "onion gold at the bulb: {r},{g},{b},{a}"
    );
    assert_eq!(pixel(&png, 2, 2)[3], 0, "a transparent corner");

    let symbolic = icons.join(format!("symbolic/apps/{APP_ID}-symbolic.svg"));
    assert_eq!(
        fs::read(symbolic).expect("the symbolic icon"),
        fs::read(
            repo()
                .join("crates/qrec-gui/resources/icons/scalable/actions/qrec-record-symbolic.svg")
        )
        .expect("the REC glyph"),
        "the app's symbolic icon is the REC glyph"
    );
    let metainfo = share.join(format!("metainfo/{APP_ID}.metainfo.xml"));
    assert_eq!(
        fs::read(&metainfo).expect("the installed metainfo"),
        fs::read(repo().join(format!("data/{APP_ID}.metainfo.xml"))).expect("the metainfo")
    );
    assert_eq!(
        fs::read(share.join("licenses/qrec/LICENSE")).expect("Qrec's installed license"),
        fs::read(repo().join("LICENSE")).expect("Qrec's license")
    );
    let license = share.join("licenses/qrec/LICENSE-lucide.txt");
    let text = fs::read_to_string(&license).expect("the Lucide license");
    assert!(
        text.contains("ISC License") && text.contains("Cole Bemis"),
        "{}",
        license.display()
    );
}

/// The package lists in packaging/distros, each with the command README
/// installs it with: what builds Qrec and what it runs with, on Arch and on
/// Debian testing and Ubuntu 26.04 (one pair for both: the same names, and
/// gstreamer1.0-plugins-bad brings the VA plugin on each).
const DISTRO_LISTS: [(&str, &str); 4] = [
    ("arch-build.txt", "sudo pacman -S --needed"),
    ("arch-run.txt", "sudo pacman -S --needed"),
    ("apt-build.txt", "sudo apt install"),
    ("apt-run.txt", "sudo apt install"),
];

/// Whether `name` is one package's name: the characters Debian's and Arch's
/// package names have.
fn is_package_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+-.@_".contains(&b))
}

/// A package list's names, in order: one per line, `#` starting a comment
/// that runs to the end of its line; blank lines don't count.
fn list_packages(list: &Path) -> Vec<String> {
    let text = fs::read_to_string(list).unwrap_or_else(|e| panic!("{}: {e}", list.display()));
    text.lines()
        .map(|line| line.split_once('#').map_or(line, |(name, _)| name).trim())
        .filter(|name| !name.is_empty())
        .map(|name| {
            assert!(
                is_package_name(name),
                "{}: one package name per line, not {name:?}",
                list.display()
            );
            name.to_owned()
        })
        .collect()
}

/// `text`'s lines as a shell reads them: a line that ends in `\` goes on
/// with the next one, whose indent becomes one space.
fn shell_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut open: Option<String> = None;
    for line in text.lines() {
        let line = match open.take() {
            Some(start) => format!("{start} {}", line.trim_start()),
            None => line.to_owned(),
        };
        match line.strip_suffix('\\') {
            Some(start) => open = Some(start.trim_end().to_owned()),
            None => lines.push(line),
        }
    }
    lines.extend(open);
    lines
}

/// README installs each list of packaging/distros as it is: one of its
/// lines, `\` continuations joined, is the list's command and then the
/// list's names in the list's order, and nothing else. packaging/distros
/// holds no list README doesn't install, and a list names each package
/// once. The command is made from the list and looked for; README's lines
/// are never picked by their first words, which other commands share (the
/// .deb's `sudo apt install ./qrec_…deb`).
#[test]
fn readme_installs_each_package_list_as_it_is() {
    let dir = repo().join("packaging/distros");
    let mut wanted: Vec<String> = DISTRO_LISTS
        .iter()
        .map(|(list, _)| (*list).to_owned())
        .collect();
    wanted.sort();
    let lists: Vec<String> = names(&dir)
        .into_iter()
        .filter(|name| name.ends_with(".txt"))
        .collect();
    assert_eq!(lists, wanted, "the lists README installs");

    let readme = fs::read_to_string(repo().join("README.md")).expect("README.md");
    let lines = shell_lines(&readme);
    for (list, install) in DISTRO_LISTS {
        let packages = list_packages(&dir.join(list));
        assert!(!packages.is_empty(), "{list} names no package");
        for (at, package) in packages.iter().enumerate() {
            assert!(
                !packages[..at].contains(package),
                "{list} names {package} twice"
            );
        }
        let command = format!("{install} {}", packages.join(" "));
        assert!(
            lines.iter().any(|line| line.trim() == command),
            "README.md doesn't install packaging/distros/{list} as it is; it needs \
             this line (wrapped with \\ if you like):\n{command}"
        );
    }
}

/// What `qrec doctor` tells Debian, Ubuntu and Arch to install is in the
/// run list README installs there: every package `install_hint` names for
/// any need, outside a Nix shell and an AppImage, is one of that list's.
/// packaging/distros/check.sh checks in those distributions' containers
/// that each exists and ships what its need is about (cli.rs's
/// `the_doctors_hints_name_packages_this_distribution_has`).
#[test]
fn the_doctors_hints_name_packages_of_the_run_lists() {
    let dir = repo().join("packaging/distros");
    for (family, list) in [
        (DistroFamily::Debian, "apt-run.txt"),
        (DistroFamily::Ubuntu, "apt-run.txt"),
        (DistroFamily::Arch, "arch-run.txt"),
    ] {
        let run = list_packages(&dir.join(list));
        let platform = HostPlatform {
            session: SessionType::Wayland,
            desktop: Desktop::Unknown,
            distro: family,
            sandbox: Sandbox::None,
            nix_shell: false,
            app_image: None,
        };
        let mut named = 0;
        for need in Need::ALL {
            for package in install_hint(need, &platform).packages {
                named += 1;
                assert!(
                    run.contains(&package),
                    "the doctor's hint for {need:?} on {family:?} names {package}, which \
                     packaging/distros/{list} doesn't install"
                );
            }
        }
        assert!(named > 0, "the doctor names no {family:?} package");
    }
}

/// The .deb's packaging, `packaging/deb/debian/<name>`, which
/// packaging/deb/build.sh makes the vendored tarball's `debian/`.
fn deb_file(name: &str) -> PathBuf {
    repo().join("packaging/deb/debian").join(name)
}

/// A field of a deb822 paragraph (debian/control, debian/copyright): its
/// name, the rest of its first line, and its continuation lines, which
/// start with a space or a tab: each without that first character, and
/// `.` (an empty line in a text) as "".
struct Field {
    name: String,
    value: String,
    more: Vec<String>,
}

impl Field {
    /// The value's lines, each trimmed, empty ones left out (Copyright's
    /// holders, Files' patterns).
    fn lines(&self) -> Vec<&str> {
        std::iter::once(self.value.as_str())
            .chain(self.more.iter().map(String::as_str))
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect()
    }
}

/// A deb822 file's paragraphs, which blank lines part (`#` lines are
/// comments).
fn deb822(path: &Path) -> Vec<Vec<Field>> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut paragraphs = Vec::new();
    let mut paragraph: Vec<Field> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !paragraph.is_empty() {
                paragraphs.push(std::mem::take(&mut paragraph));
            }
        } else if line.starts_with('#') {
            continue;
        } else if let Some(more) = line.strip_prefix([' ', '\t']) {
            let field = paragraph.last_mut().unwrap_or_else(|| {
                panic!("{}: a continuation with no field: {line:?}", path.display())
            });
            let more = if more.trim() == "." { "" } else { more };
            field.more.push(more.to_owned());
        } else {
            let (name, value) = line
                .split_once(':')
                .unwrap_or_else(|| panic!("{}: not `Field: value`: {line:?}", path.display()));
            paragraph.push(Field {
                name: name.to_owned(),
                value: value.trim().to_owned(),
                more: Vec::new(),
            });
        }
    }
    if !paragraph.is_empty() {
        paragraphs.push(paragraph);
    }
    paragraphs
}

/// `paragraph`'s field `name`.
fn field<'a>(paragraph: &'a [Field], name: &str) -> Option<&'a Field> {
    paragraph.iter().find(|field| field.name == name)
}

/// A relation field's relations (`Depends: a, b (>= 1), c | d,`), each as
/// written, its spaces squeezed: "a", "b (>= 1)", "c | d".
fn relations(paragraph: &[Field], name: &str) -> Vec<String> {
    let field = field(paragraph, name).unwrap_or_else(|| panic!("debian/control: no {name}"));
    field
        .lines()
        .join(" ")
        .split(',')
        .map(|relation| relation.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|relation| !relation.is_empty())
        .collect()
}

/// The apt run list's packages that the .deb recommends instead of
/// depending on them: Qrec runs without them, with less (`wl-copy` keeps a
/// copied frame after Qrec quits; the portal records screens on Wayland,
/// with the backend the desktop brings).
const DEB_RECOMMENDS: [&str; 2] = ["wl-clipboard", "xdg-desktop-portal"];

/// What the .deb recommends besides the apt run list's packages: the VA-API
/// drivers for Intel GPUs (i965 and the free iHD), which README's
/// from-source section leaves to the reader, by GPU, and Ubuntu's desktop
/// doesn't install.
const DEB_RECOMMENDS_ALSO: [&str; 1] = ["va-driver-all"];

/// The .deb asks for what README's apt run list installs
/// (packaging/distros/apt-run.txt): debian/control's Depends names each of
/// its packages but [`DEB_RECOMMENDS`] and the libraries Qrec links, which
/// dpkg-shlibdeps puts in `${shlibs:Depends}` (packaging/deb/build.sh
/// checks that the built .deb's Depends names them), and its Recommends are
/// [`DEB_RECOMMENDS`] and [`DEB_RECOMMENDS_ALSO`]. Each relation is one
/// package's name, once, so that they compare name for name. And the .deb
/// builds with the apt build list's packages: each is one of its
/// Build-Depends.
#[test]
fn the_debs_relations_are_the_apt_lists() {
    let paragraphs = deb822(&deb_file("control"));
    let [source, binary] = paragraphs.as_slice() else {
        panic!("debian/control: a source paragraph and the binary one");
    };
    assert_eq!(
        field(binary, "Package").map(|f| f.value.as_str()),
        Some("qrec")
    );
    let mut depends = relations(binary, "Depends");
    for substvar in ["${misc:Depends}", "${shlibs:Depends}"] {
        let at = depends.iter().position(|relation| relation == substvar);
        let at = at.unwrap_or_else(|| panic!("debian/control's Depends: no {substvar}"));
        depends.remove(at);
    }
    let recommends = relations(binary, "Recommends");
    let mut seen: Vec<&String> = Vec::new();
    for relation in depends.iter().chain(&recommends) {
        assert!(
            is_package_name(relation) && !seen.contains(&relation),
            "debian/control: {relation:?} isn't one package's name, or is there twice: \
             Depends and Recommends are the run list's names, without versions"
        );
        seen.push(relation);
    }

    let dir = repo().join("packaging/distros");
    let run = list_packages(&dir.join("apt-run.txt"));
    let sorted = |names: Vec<&str>| {
        let mut names: Vec<String> = names.into_iter().map(str::to_owned).collect();
        names.sort();
        names
    };
    for package in DEB_RECOMMENDS {
        assert!(
            run.iter().any(|name| name == package),
            "{package} isn't in packaging/distros/apt-run.txt any more: the .deb needn't recommend it"
        );
    }
    for package in DEB_RECOMMENDS_ALSO {
        assert!(
            !run.iter().any(|name| name == package),
            "{package} is in packaging/distros/apt-run.txt now: it needs no exception"
        );
    }
    let wanted = run
        .iter()
        .map(String::as_str)
        .filter(|name| !name.starts_with("lib") && !DEB_RECOMMENDS.contains(name));
    assert_eq!(
        sorted(depends.iter().map(String::as_str).collect()),
        sorted(wanted.collect()),
        "debian/control's Depends (but the substvars) against packaging/distros/apt-run.txt's \
         packages but the libraries and DEB_RECOMMENDS"
    );
    assert_eq!(
        sorted(recommends.iter().map(String::as_str).collect()),
        sorted(
            DEB_RECOMMENDS
                .into_iter()
                .chain(DEB_RECOMMENDS_ALSO)
                .collect()
        ),
        "debian/control's Recommends"
    );

    // `name (>= version)`: the name.
    let build: Vec<String> = relations(source, "Build-Depends")
        .iter()
        .map(|relation| {
            relation
                .split([' ', '('])
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    for package in list_packages(&dir.join("apt-build.txt")) {
        assert!(
            build.contains(&package),
            "packaging/distros/apt-build.txt's {package} isn't one of debian/control's Build-Depends"
        );
    }
}

/// Whether DEP-5's file pattern matches `path`: `*` is any characters, `/`
/// too, and `?` one; every other character is itself.
fn dep5_matches(pattern: &[u8], path: &[u8]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((b'*', rest)) => (0..=path.len()).any(|at| dep5_matches(rest, &path[at..])),
        Some((&wanted, rest)) => path
            .split_first()
            .is_some_and(|(&c, tail)| (wanted == b'?' || wanted == c) && dep5_matches(rest, tail)),
    }
}

/// DEP-5's name for a license of [`LICENSES`]: its SPDX id, but Expat for
/// MIT.
fn dep5_name(spdx: &str) -> &str {
    if spdx == "MIT" { "Expat" } else { spdx }
}

/// The license debian/copyright gives the crates in the tarball's vendor/:
/// each crate's own, which it names without reproducing (THIRD-PARTY.md).
const VENDORED_CRATES: &str = "vendored-crates";

/// The license of packaging/aur/, the AUR packages' recipes and the scripts
/// that test and publish them, as the AUR asks: packaging/aur/LICENSE is its
/// text, with their copyright line.
const AUR_LICENSE: &str = "0BSD";

/// The files under `dir`, each as a path from it, sorted.
fn files_under(dir: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for name in names(dir) {
        let path = dir.join(&name);
        if path.is_dir() {
            files.extend(
                files_under(&path)
                    .into_iter()
                    .map(|file| format!("{name}/{file}")),
            );
        } else {
            files.push(name);
        }
    }
    files
}

/// The GUI's icons that are Qrec's own art, not Lucide's
/// (LICENSE-lucide.txt names them).
const QREC_ICONS: [&str; 2] = ["qrec-record-symbolic.svg", "qrec-stop-symbolic.svg"];

/// `text`'s words, one space apart.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A debian/copyright paragraph's License: its first line, the license's
/// name (or names, with `and` and `or`).
fn license_of(paragraph: &[Field]) -> &str {
    let license = field(paragraph, "License").expect("each paragraph's License");
    &license.value
}

/// The Files paragraph that gives `file` its license: the last whose
/// patterns match it, as DEP-5 has it.
fn copyright_of<'a>(files: &[&'a Vec<Field>], file: &str) -> &'a [Field] {
    let found = files.iter().rev().find(|paragraph| {
        let patterns = field(paragraph, "Files").expect("Files").lines();
        patterns
            .iter()
            .flat_map(|line| line.split_whitespace())
            .any(|pattern| dep5_matches(pattern.as_bytes(), file.as_bytes()))
    });
    found.unwrap_or_else(|| panic!("debian/copyright: no Files paragraph for {file}"))
}

/// debian/copyright (DEP-5, /usr/share/doc/qrec/copyright: the .deb keeps
/// its licenses there, not in share/licenses) gives each file of the
/// tarball the .deb is built from the license [`LICENSES`] says, in DEP-5's
/// names: Qrec's for its code and its art, the OFL for each font and its
/// OFL text, with that text's copyright line, Lucide's ISC and Expat for
/// the GUI's icons but Qrec's own, 0BSD for packaging/aur/ ([`AUR_LICENSE`])
/// and the crates' own for vendor/. Every name used has one text, from the
/// repository's own: the GPL's notice pointing at Debian's copy, Lucide's
/// ISC and MIT texts, the fonts' OFL, packaging/aur/LICENSE's 0BSD.
#[test]
fn the_debs_copyright_names_the_licenses() {
    let path = deb_file("copyright");
    let paragraphs = deb822(&path);
    let (header, rest) = paragraphs.split_first().expect("debian/copyright's header");
    assert_eq!(
        field(header, "Format").map(|f| f.value.as_str()),
        Some("https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/")
    );
    let (files, texts): (Vec<&Vec<Field>>, Vec<&Vec<Field>>) = rest
        .iter()
        .partition(|paragraph| field(paragraph, "Files").is_some());
    let license = |file: &str| license_of(copyright_of(&files, file));

    let qrec = dep5_name(LICENSES[0].0);
    for file in [
        "Cargo.toml",
        "crates/qrec-core/src/lib.rs",
        "data/icons/hicolor/scalable/apps/com.rsensato.qrec.svg",
        "data/fonts/SHA256SUMS",
    ] {
        assert_eq!(license(file), qrec, "{file}");
    }

    // Each font and its OFL text, with the copyright line that text starts
    // with.
    for file in FILES {
        let text = format!("OFL-{}.txt", family(file));
        let ofl = fs::read_to_string(repo().join("data/fonts").join(&text)).expect("the OFL text");
        let first = ofl.lines().next().unwrap_or_default();
        let holder = first.strip_prefix("Copyright ").unwrap_or(first);
        for file in [file, text.as_str()] {
            let found = copyright_of(&files, &format!("data/fonts/{file}"));
            assert_eq!(license_of(found), "OFL-1.1", "data/fonts/{file}");
            let copyright = field(found, "Copyright").expect("Copyright");
            assert_eq!(copyright.lines(), [holder], "data/fonts/{file}");
        }
    }

    // The GUI's icons: Lucide's, with its copyright lines, but Qrec's own.
    let icons = "crates/qrec-gui/resources/icons";
    let lucide = fs::read_to_string(repo().join(icons).join("LICENSE-lucide.txt"))
        .expect("LICENSE-lucide.txt");
    for own in QREC_ICONS {
        assert!(
            lucide.contains(own),
            "LICENSE-lucide.txt doesn't call {own} Qrec's"
        );
    }
    let actions = repo().join(icons).join("scalable/actions");
    for svg in names(&actions) {
        let file = format!("{icons}/scalable/actions/{svg}");
        let found = copyright_of(&files, &file);
        if QREC_ICONS.contains(&svg.as_str()) {
            assert_eq!(license_of(found), qrec, "{file}");
        } else {
            assert_eq!(license_of(found), "ISC and Expat", "{file}");
            for holder in field(found, "Copyright").expect("Copyright").lines() {
                assert!(
                    lucide.contains(&format!("Copyright (c) {holder}")),
                    "{file}: LICENSE-lucide.txt has no `Copyright (c) {holder}`"
                );
            }
        }
    }
    // packaging/aur/: 0BSD, with the copyright line of its LICENSE, which
    // the AUR's copies carry.
    let aur = repo().join("packaging/aur");
    let aur_license = fs::read_to_string(aur.join("LICENSE")).expect("packaging/aur/LICENSE");
    let first = aur_license.lines().next().unwrap_or_default();
    let aur_holder = first.strip_prefix("Copyright (C) ").unwrap_or(first);
    let aur_files = files_under(&aur);
    assert!(
        aur_files.iter().any(|file| file == "qrec/PKGBUILD"),
        "packaging/aur: {aur_files:?}"
    );
    for file in aur_files {
        let file = format!("packaging/aur/{file}");
        let found = copyright_of(&files, &file);
        assert_eq!(license_of(found), AUR_LICENSE, "{file}");
        let copyright = field(found, "Copyright").expect("Copyright");
        assert_eq!(copyright.lines(), [aur_holder], "{file}");
    }

    // vendor/: the crates the tarball adds, each under its own license.
    let crate_file = "vendor/libc-0.2.0/src/lib.rs";
    assert_eq!(license(crate_file), VENDORED_CRATES, "{crate_file}");

    // The names the Files paragraphs use, each with one text.
    let mut used: Vec<&str> = files
        .iter()
        .flat_map(|paragraph| license_of(paragraph).split(" and "))
        .flat_map(|names| names.split(" or "))
        .collect();
    used.sort_unstable();
    used.dedup();
    let mut wanted: Vec<&str> = LICENSES
        .iter()
        .map(|(spdx, _)| dep5_name(spdx))
        .chain([AUR_LICENSE, VENDORED_CRATES])
        .collect();
    wanted.sort_unstable();
    assert_eq!(used, wanted, "the licenses debian/copyright uses");
    let mut given: Vec<&str> = texts
        .iter()
        .map(|paragraph| license_of(paragraph))
        .collect();
    given.sort_unstable();
    assert_eq!(given, wanted, "one text for each license used");

    let text = |name: &str| -> Vec<String> {
        let found = texts.iter().find(|paragraph| license_of(paragraph) == name);
        let found = found.unwrap_or_else(|| panic!("debian/copyright: no {name} text"));
        let license = field(found, "License").expect("License");
        license
            .more
            .iter()
            .map(|line| line.trim_end().to_owned())
            .collect()
    };
    let gpl = squeeze(&text(qrec).join(" "));
    for wanted in [
        "either version 3 of the License, or (at your option) any later version.",
        "\"/usr/share/common-licenses/GPL-3\"",
    ] {
        assert!(gpl.contains(wanted), "the {qrec} text: no {wanted}");
    }
    for name in ["ISC", "Expat"] {
        let given = squeeze(&text(name).join(" "));
        assert!(
            given.len() > 400 && squeeze(&lucide).contains(&given),
            "the {name} text isn't LICENSE-lucide.txt's"
        );
    }
    for file in FILES {
        let path = repo().join(format!("data/fonts/OFL-{}.txt", family(file)));
        let ofl = fs::read_to_string(&path).expect("the OFL text");
        let license: Vec<String> = ofl
            .lines()
            .skip_while(|line| !line.starts_with("SIL OPEN FONT LICENSE Version 1.1"))
            .map(|line| line.trim_end().to_owned())
            .collect();
        assert!(license.len() > 80, "{}: no OFL 1.1", path.display());
        assert_eq!(
            text("OFL-1.1"),
            license,
            "the OFL-1.1 text isn't {}'s",
            path.display()
        );
    }
    let zero_bsd: Vec<String> = aur_license
        .lines()
        .skip_while(|line| !line.starts_with("Permission to use"))
        .map(|line| line.trim_end().to_owned())
        .collect();
    assert!(zero_bsd.len() > 5, "packaging/aur/LICENSE: no 0BSD text");
    assert_eq!(
        text(AUR_LICENSE),
        zero_bsd,
        "the 0BSD text isn't packaging/aur/LICENSE's"
    );
    assert!(
        !text(VENDORED_CRATES).is_empty(),
        "debian/copyright: the vendored crates' text"
    );
}

/// The AUR package `name`'s recipe, `packaging/aur/<name>/PKGBUILD`
/// (packaging/aur/README.md).
fn pkgbuild(name: &str) -> String {
    let path = repo().join("packaging/aur").join(name).join("PKGBUILD");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The words of the shell value `text` starts with, as bash reads them:
/// quotes (`'…'`, `"…"`) taken off and nothing expanded (`$pkgver` stays
/// as written), `#` at a word's start commenting out the rest of its line.
/// An array, `(` first, runs to its `)`; any other value to its line's end.
fn shell_value(text: &str) -> Vec<String> {
    let (array, text) = match text.strip_prefix('(') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some(end) if end == c => break,
                        Some('\\') if c == '"' => word.extend(chars.next()),
                        Some(other) => word.push(other),
                        None => panic!("a {c} without its end: {text}"),
                    }
                }
            }
            '#' if word.is_none() => {
                chars.by_ref().find(|&c| c == '\n');
                if !array {
                    break;
                }
            }
            ')' if array => {
                words.extend(word);
                return words;
            }
            '\n' if !array => break,
            c if c.is_whitespace() => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    assert!(!array, "an array without its ): {text}");
    words.extend(word);
    words
}

/// The words a PKGBUILD assigns `name` ([`shell_value`]): it does so once,
/// at the start of a line (`name=…`).
fn pkgbuild_value(text: &str, name: &str) -> Vec<String> {
    let assignment = format!("\n{name}=");
    let starts: Vec<usize> = text
        .match_indices(&assignment)
        .map(|(at, _)| at + assignment.len())
        .collect();
    let [start] = starts.as_slice() else {
        panic!(
            "the PKGBUILD assigns {name} {} times, not once",
            starts.len()
        );
    };
    shell_value(&text[*start..])
}

/// The one word a PKGBUILD assigns `name`.
fn pkgbuild_word(text: &str, name: &str) -> String {
    let value = pkgbuild_value(text, name);
    let [word] = value.as_slice() else {
        panic!("the PKGBUILD's {name}: one word, not {value:?}");
    };
    word.clone()
}

/// A PKGBUILD function's commands: the lines between `name() {` and the `}`
/// that starts a line, trimmed, but blank lines and comments.
fn pkgbuild_function(text: &str, name: &str) -> Vec<String> {
    let start = format!("\n{name}() {{\n");
    let (_, body) = text
        .split_once(&start)
        .unwrap_or_else(|| panic!("the PKGBUILD has no {name}()"));
    let (body, _) = body
        .split_once("\n}\n")
        .unwrap_or_else(|| panic!("the PKGBUILD's {name}() has no }}"));
    body.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// The workspace's `key = "value"` (Cargo.toml's `[workspace.package]`).
fn workspace_value(key: &str) -> String {
    let cargo = fs::read_to_string(repo().join("Cargo.toml")).expect("the workspace manifest");
    let prefix = format!("{key} = \"");
    let found: Vec<&str> = cargo
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix)?.strip_suffix('"'))
        .collect();
    let [value] = found.as_slice() else {
        panic!("Cargo.toml: one {key}, not {found:?}");
    };
    (*value).to_owned()
}

/// The AUR's `qrec` (packaging/aur/README.md) builds the release. Its
/// pkgver is the workspace's version, which the release commit sets, and
/// its pkgrel 1: the AUR's copy has its own. Its one source is the vendored
/// tarball the release attaches (packaging/source-tarball.sh), under a
/// local name that has the pkgrel, so that a tarball attached again under
/// the same name is never a stale cached file; it downloads no fonts, which
/// the tarball has. The tarball's sum is the PKGBUILD's one `'SKIP'`, which
/// the AUR's copy, and packaging/aur/test.sh's, replace with its sha256.
/// build() makes the release binary offline and frozen, from the tarball's
/// vendor/, the lints the workspace denies capped to warnings for a newer
/// rustc; check() runs the pure core's tests, as the Nix package and the
/// .deb do; package() installs the binary and data/install.sh's tree under
/// /usr, every license text in /usr/share/licenses/qrec, where Arch keeps a
/// package's. It names the licenses of what it installs ([`LICENSES`]), its
/// maintainer as the .deb does, and the PKGBUILD's own license, 0BSD, as
/// the AUR asks: its text is packaging/aur/LICENSE.
#[test]
fn the_aur_package_builds_the_release_tarball() {
    let text = pkgbuild("qrec");
    let word = |name: &str| pkgbuild_word(&text, name);
    let value = |name: &str| pkgbuild_value(&text, name);

    // `Name <user@host.tld>`, the AUR's way: `Name <user at host dot tld>`.
    let paragraphs = deb822(&deb_file("control"));
    let maintainer = paragraphs
        .first()
        .and_then(|source| field(source, "Maintainer"))
        .expect("debian/control's Maintainer");
    let (name, email) = maintainer
        .value
        .split_once(" <")
        .expect("Maintainer: Name <email>");
    let email = email.replace('@', " at ").replace('.', " dot ");
    let mut lines = text.lines();
    assert_eq!(
        lines.next().map(str::to_owned),
        Some(format!("# Maintainer: {name} <{email}")),
        "the .deb's maintainer"
    );
    assert_eq!(lines.next(), Some("# SPDX-License-Identifier: 0BSD"));

    let version = workspace_value("version");
    let repository = workspace_value("repository");
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
    assert_eq!(word("pkgname"), "qrec");
    assert_eq!(
        word("pkgver"),
        version,
        "the release commit sets packaging/aur/qrec/PKGBUILD's pkgver"
    );
    assert_eq!(word("pkgrel"), "1", "the AUR's copy has the AUR's pkgrel");
    assert_eq!(word("url"), repository);
    assert_eq!(value("arch"), ["x86_64"]);
    let spdx: Vec<&str> = LICENSES.iter().map(|(spdx, _)| *spdx).collect();
    assert_eq!(value("license"), spdx, "the licenses of what ships");
    assert_eq!(value("options"), ["!debug"]);
    assert_eq!(word("_src"), "qrec-$pkgver", "the tarball's top folder");
    let tarball = "qrec-$pkgver-vendored.tar.xz";
    assert_eq!(
        value("source"),
        [format!(
            "qrec-$pkgver-$pkgrel-vendored.tar.xz::{repository}/releases/download/v$pkgver/{tarball}"
        )],
        "the release's vendored tarball, and nothing else"
    );
    assert_eq!(value("sha256sums"), ["SKIP"]);
    assert_eq!(
        text.matches("'SKIP'").count(),
        1,
        "one 'SKIP', the tarball's sum, which test.sh fills in"
    );

    let has = |function: &str, command: &str| {
        let commands = pkgbuild_function(&text, function);
        assert!(
            commands.iter().any(|line| line == command),
            "the PKGBUILD's {function}() doesn't run `{command}`: {commands:#?}"
        );
    };
    has(
        "build",
        "export RUSTFLAGS=\"${RUSTFLAGS:-} --cap-lints=warn\"",
    );
    has("build", "cargo build --frozen --release -p qrec");
    has("check", "cargo test --frozen --release -p qrec-core");
    has(
        "package",
        "install -Dm755 target/release/qrec \"$pkgdir/usr/bin/qrec\"",
    );
    has("package", "sh data/install.sh \"$pkgdir/usr\" \"$pkgname\"");

    let path = repo().join("packaging/aur/LICENSE");
    let license = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(
        license.starts_with(&format!("Copyright (C) 2026 {name}\n"))
            && squeeze(&license).contains(
                "Permission to use, copy, modify, and/or distribute this software for any \
                 purpose with or without fee is hereby granted. THE SOFTWARE IS PROVIDED \"AS IS\""
            ),
        "{}: the 0BSD license",
        path.display()
    );
}

/// The text of `text` from the first `from` to the end of the first `to`
/// after it.
fn section<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let start = text
        .find(from)
        .unwrap_or_else(|| panic!("the PKGBUILD has no {from:?}"));
    let length = text[start..]
        .find(to)
        .unwrap_or_else(|| panic!("the PKGBUILD has no {to:?} after {from:?}"))
        + to.len();
    &text[start..start + length]
}

/// The AUR's `qrec-git` (packaging/aur/README.md) builds the repository's
/// main with qrec's recipe: the same maintainer and license lines, the same
/// lines from pkgdesc to options (the metadata and what it depends on, which
/// [`the_aur_packages_depends_are_the_arch_lists`] holds to the Arch lists)
/// and the same build(), check() and package(), as written. Its one source
/// is the repository's git; pkgver() makes its version of git describe's,
/// `v0.2.1-19-g46f182a` giving `0.2.1.r19.g46f182a` (the tags are
/// annotated), with the sed packaging/aur/test.sh and publish.sh use for
/// the same; prepare() fetches every crate Cargo.lock names, so that build()
/// and check() run frozen and offline, as qrec's. It provides qrec at its
/// version and conflicts with it. Its pkgver here is the workspace's, which
/// the release commit sets as qrec's, and its pkgrel 1: the AUR's copy has
/// the version of the commit it was published from, and the AUR's pkgrel.
#[test]
fn the_aur_git_package_builds_main_with_qrecs_recipe() {
    let qrec = pkgbuild("qrec");
    let text = pkgbuild("qrec-git");
    let word = |name: &str| pkgbuild_word(&text, name);
    let value = |name: &str| pkgbuild_value(&text, name);

    let header = |text: &str| text.lines().take(2).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        header(&text),
        header(&qrec),
        "qrec's maintainer and license"
    );
    let shared = |text: &str| section(text, "\npkgdesc=", "\noptions=('!debug')\n").to_owned();
    assert_eq!(
        shared(&text),
        shared(&qrec),
        "qrec-git's lines from pkgdesc to options aren't qrec's"
    );
    let tail = |text: &str| {
        let (_, tail) = text
            .split_once("\nbuild() {\n")
            .expect("the PKGBUILD has a build()");
        tail.to_owned()
    };
    assert_eq!(
        tail(&text),
        tail(&qrec),
        "qrec-git's build(), check() and package() aren't qrec's"
    );

    let version = workspace_value("version");
    let repository = workspace_value("repository");
    assert_eq!(word("pkgname"), "qrec-git");
    assert_eq!(
        word("pkgver"),
        version,
        "the release commit sets packaging/aur/qrec-git/PKGBUILD's pkgver too"
    );
    assert_eq!(word("pkgrel"), "1", "the AUR's copy has the AUR's pkgrel");
    assert_eq!(value("makedepends"), ["cargo", "git"]);
    assert_eq!(value("provides"), ["qrec=$pkgver"]);
    assert_eq!(value("conflicts"), ["qrec"]);
    assert_eq!(word("_src"), "qrec", "the source's folder");
    assert_eq!(
        value("source"),
        [format!("qrec::git+{repository}.git")],
        "the repository's git, and nothing else"
    );
    assert_eq!(value("sha256sums"), ["SKIP"]);
    assert_eq!(text.matches("'SKIP'").count(), 1, "the git source's");

    let describe = "sed 's/^v//;s/\\([^-]*-g\\)/r\\1/;s/-/./g'";
    assert_eq!(
        pkgbuild_function(&text, "pkgver"),
        [
            "cd \"$_src\"".to_owned(),
            format!("git describe --long --abbrev=7 | {describe}"),
        ]
    );
    for script in ["test.sh", "publish.sh"] {
        let path = repo().join("packaging/aur").join(script);
        let script =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(
            script.contains(describe),
            "{} doesn't make pkgver()'s version of git describe's with its sed, {describe}",
            path.display()
        );
    }
    assert_eq!(
        pkgbuild_function(&text, "prepare"),
        [
            "cd \"$_src\"",
            "export RUSTUP_TOOLCHAIN=stable",
            "cargo fetch --locked --target host-tuple",
        ]
    );
}

/// The Arch run list's packages that the AUR's qrec suggests instead of
/// depending on them (optdepends): Qrec runs without them, with less
/// (`wl-copy` keeps a copied frame after Qrec quits).
const AUR_OPTDEPENDS: [&str; 1] = ["wl-clipboard"];

/// What the AUR's qrec depends on besides the Arch run list's packages: the
/// libraries Qrec links that those don't bring by name (namcap, which
/// packaging/aur/test.sh runs, wants each), and hicolor-icon-theme, which
/// owns the app icon's folders.
const AUR_DEPENDS_ALSO: [&str; 9] = [
    "cairo",
    "glib2",
    "glibc",
    "graphene",
    "gstreamer",
    "gtk4",
    "hicolor-icon-theme",
    "libgcc",
    "pango",
];

/// The AUR's qrec asks for what README's Arch run list installs
/// (packaging/distros/arch-run.txt): its depends are that list's packages
/// but [`AUR_OPTDEPENDS`], and [`AUR_DEPENDS_ALSO`]; its optdepends
/// (`name: what for`) have [`AUR_OPTDEPENDS`] and depend on nothing it
/// depends on. Each is one package's name, once, so that they compare
/// name for name. It builds with the Arch build list's packages: cargo
/// (the list's rust, which provides it) is its one makedepends, makepkg
/// assumes base-devel, and the rest are depends.
#[test]
fn the_aur_packages_depends_are_the_arch_lists() {
    let text = pkgbuild("qrec");
    let depends = pkgbuild_value(&text, "depends");
    let optdepends: Vec<String> = pkgbuild_value(&text, "optdepends")
        .iter()
        .map(|optdepend| {
            let (name, why) = optdepend
                .split_once(": ")
                .unwrap_or_else(|| panic!("optdepends: `name: what for`, not {optdepend:?}"));
            assert!(!why.trim().is_empty(), "optdepends: what {name} is for");
            name.to_owned()
        })
        .collect();
    let mut seen: Vec<&String> = Vec::new();
    for name in depends.iter().chain(&optdepends) {
        assert!(
            is_package_name(name) && !seen.contains(&name),
            "the PKGBUILD: {name:?} isn't one package's name, or is there twice: depends and \
             optdepends name packages, without versions"
        );
        seen.push(name);
    }

    let dir = repo().join("packaging/distros");
    let run = list_packages(&dir.join("arch-run.txt"));
    for package in AUR_OPTDEPENDS {
        assert!(
            run.iter().any(|name| name == package),
            "{package} isn't in packaging/distros/arch-run.txt any more: the PKGBUILD needn't \
             suggest it"
        );
        assert!(
            optdepends.iter().any(|name| name == package),
            "the PKGBUILD's optdepends don't suggest {package}"
        );
    }
    for package in AUR_DEPENDS_ALSO {
        assert!(
            !run.iter().any(|name| name == package),
            "{package} is in packaging/distros/arch-run.txt now: it needs no exception"
        );
    }
    let mut wanted: Vec<&str> = run
        .iter()
        .map(String::as_str)
        .filter(|name| !AUR_OPTDEPENDS.contains(name))
        .chain(AUR_DEPENDS_ALSO)
        .collect();
    wanted.sort_unstable();
    let mut given: Vec<&str> = depends.iter().map(String::as_str).collect();
    given.sort_unstable();
    assert_eq!(
        given, wanted,
        "the PKGBUILD's depends against packaging/distros/arch-run.txt's packages but \
         AUR_OPTDEPENDS, and AUR_DEPENDS_ALSO"
    );

    assert_eq!(pkgbuild_value(&text, "makedepends"), ["cargo"]);
    for package in list_packages(&dir.join("arch-build.txt")) {
        assert!(
            ["base-devel", "rust"].contains(&package.as_str()) || depends.contains(&package),
            "packaging/distros/arch-build.txt's {package} isn't one of the PKGBUILD's depends"
        );
    }
}
