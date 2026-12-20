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

/// A package list's names, in order: one per line, `#` starting a comment
/// that runs to the end of its line; blank lines don't count.
fn list_packages(list: &Path) -> Vec<String> {
    let text = fs::read_to_string(list).unwrap_or_else(|e| panic!("{}: {e}", list.display()));
    text.lines()
        .map(|line| line.split_once('#').map_or(line, |(name, _)| name).trim())
        .filter(|name| !name.is_empty())
        .map(|name| {
            // The characters Debian's and Arch's package names have.
            let one = name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+-.@_".contains(&b));
            assert!(
                one,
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
