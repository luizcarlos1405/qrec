//! WP7's cases (docs/GUI.md G§7 WP7, G§8.4) in a nested headless sway: the
//! S14 bin with its selection, keys, preview and drag, and the app its Open
//! log starts (A§8.10's environment); the export panel's setup (S15a,
//! S15c), running (S15b, passive), done (S16), failed (S17); the S16b
//! toast; a CLI export in the panel; the overwrite modal and a refused
//! path (D-24); the S18 purge from the bin. Each checks its regions,
//! labels and hints, the a11y walk and no panic, and leaves a
//! `-compare.png` next to its approved frame for the eye.
//!
//! `cargo test -p qrec --test gui_bin_export -- --ignored --test-threads=1`
//! (inside the dev shell: sway, grim, wtype, dbus-daemon; pixman, or GL
//! with `QREC_TEST_WLR=gles2`). Screenshots and logs go to
//! `tmp/gui-shots/wp7/`. "Change…" never opens a portal here: the window
//! takes its paths from `QREC_GUI_TEST_SAVE_AS` (G§9 R7).

#[path = "support/fail_ffmpeg.rs"]
mod fail_ffmpeg;
mod gui_support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use gui_support::{
    BRIEF_REGIONS, CLI_TIMEOUT, Launch, MERGED_REGIONS, Nested, Options, TOOL_TIMEOUT,
    assert_regions, poll, reap_within, wait_for_gui_host,
};
use qrec_core::state::{CanvasMode, UiState};
use qrec_core::{ClipId, LayerId};
use qrec_shell::testkit::design::{DesignVariant, design_fixture, write_ui};
use qrec_shell::testkit::run_tool;
use serde_json::{Value, json};

const OPEN: Duration = Duration::from_secs(60);
const EXIT: Duration = Duration::from_secs(20);
const AREA: &str = "wp7";
/// S15a's local now (G§8.4): the auto name reads BRIEF's.
const NOW: &str = "2026-10-14T15:30:12";

// ---------------------------------------------------------------- helpers

fn fixture(nested: &Nested, name: &str, variant: DesignVariant, ui: Option<UiState>) -> PathBuf {
    let dir = nested.env.empty_dir(name);
    design_fixture(&dir, variant);
    if let Some(ui) = ui {
        write_ui(&dir, &ui);
    }
    dir
}

/// S06's UI: Program, c2d0 selected, the playhead at 2437, Face (L2)
/// selected (the inspector the frames draw under the panel, as
/// gui_panel's S06).
fn program_ui() -> UiState {
    UiState {
        canvas_mode: CanvasMode::Program,
        selection: vec![ClipId::from_raw("c2d0")],
        playhead: 2437,
        selected_layer: Some(LayerId::numbered(2)),
        ..UiState::default()
    }
}

/// The Smoke fixture's S06 (S16, S16b, D-24): its middle clip c1b2 (take
/// 3, frames 30–60) selected with the playhead inside it at 45, Face (L2)
/// selected, as the frames select take 5's c2d0 at 2437. (S06's own preset
/// named a clip and a playhead the 90-frame Smoke timeline doesn't have:
/// nothing was selected, and the ruler's corner read 00:01:21:07 over a
/// 00:00:03:00 transport, WP7 integration audit.)
fn smoke_ui() -> UiState {
    UiState {
        canvas_mode: CanvasMode::Program,
        selection: vec![ClipId::from_raw("c1b2")],
        playhead: 45,
        selected_layer: Some(LayerId::numbered(2)),
        ..UiState::default()
    }
}

/// S14's: S06 with the bin open.
fn bin_ui() -> UiState {
    UiState {
        bin_open: true,
        ..program_ui()
    }
}

/// `ui.reduced_motion = true` in the user's `config.toml`.
fn reduced_motion(nested: &Nested) {
    let config = nested.env.config_home().join("qrec");
    fs::create_dir_all(&config).expect("the config folder");
    fs::write(config.join("config.toml"), "[ui]\nreduced_motion = true\n").expect("config.toml");
}

fn open(nested: &mut Nested, project: &Path, launch: Launch) {
    nested.launch(project, launch);
    wait_for_gui_host(nested, project, OPEN);
    let gui = nested.window(0);
    gui.wait_phase("open", OPEN);
    gui.wait_idle();
}

/// BRIEF's meter readings, pinned (G§8.4 `QREC_GUI_TEST_LEVELS`, as
/// gui_panel's): A1 at −22/−16 dBFS, A2 at −52/−48.
const DESIGN_LEVELS: &str = "alsa_input.fake=-22/-16,alsa_output.fake.monitor=-52/-48";

/// The launch every case uses: the a11y walk on, S15a's now, the meters
/// pinned.
fn launch() -> Launch {
    Launch::a11y()
        .with_env("QREC_GUI_TEST_NOW", NOW)
        .with_env("QREC_GUI_TEST_LEVELS", DESIGN_LEVELS)
}

/// The shot next to the approved frame (G§8.4 check 4), whole or both
/// cropped to `crop` (`w:h:x:y`, logical px: at an output scale the crop is
/// the shot's device px and the frame is scaled up to them).
fn compare(nested: &Nested, shot: &Path, frame: &str, crop: Option<&str>, suffix: &str) {
    let png = gui_support::repo().join("design/screens").join(frame);
    if !png.exists() {
        return;
    }
    let out = shot.with_file_name(format!(
        "{}-compare{suffix}.png",
        shot.file_stem().unwrap_or_default().to_string_lossy()
    ));
    let s = nested.opts.scale;
    let filter = match crop {
        Some(c) => {
            let c: Vec<String> = c
                .split(':')
                .map(|v| {
                    nested
                        .opts
                        .px(v.parse().expect("a crop's number"))
                        .to_string()
                })
                .collect();
            let c = c.join(":");
            format!("[0]crop={c}[a];[1]scale=iw*{s}:ih*{s},crop={c}[b];[a][b]hstack=inputs=2")
        }
        None => "[0]scale=1600:1000[a];[1]scale=1600:1000[b];[a][b]hstack=inputs=2".to_owned(),
    };
    let run = run_tool(
        Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-i"])
            .arg(shot)
            .arg("-i")
            .arg(&png)
            .args(["-filter_complex", &filter])
            .arg(&out),
        TOOL_TIMEOUT,
    );
    assert!(
        run.status.success(),
        "the comparison of {}: {}",
        shot.display(),
        run.stderr
    );
}

/// The hint bar's items as BRIEF writes them (`[Ctrl][K] Commands`).
fn hints(nested: &mut Nested) -> Vec<String> {
    let reply = nested.window(0).ctl(json!({"op": "hints"}));
    reply["items"]
        .as_array()
        .unwrap_or_else(|| panic!("hints: {reply}"))
        .iter()
        .map(|item| {
            let keys: Vec<String> = item["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|chord| {
                    chord
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|cap| format!("[{}]", cap.as_str().unwrap_or("?")))
                        .collect()
                })
                .collect();
            let label = item["label"].as_str().unwrap_or("?");
            let mut text = if keys.is_empty() {
                label.to_owned()
            } else {
                format!("{} {label}", keys.join(" "))
            };
            if item["enabled"] == false {
                text.push_str(" (disabled)");
            }
            text
        })
        .collect()
}

/// The a11y walk is empty, no panic was caught and no critical printed.
fn assert_clean(nested: &mut Nested) {
    let gui = nested.window(0);
    let reply = gui.ctl(json!({"op": "a11y"}));
    assert_eq!(reply["ok"], true, "a11y: {reply}");
    let local = gui.local();
    assert_eq!(local["panics"], 0, "{local}");
    gui.assert_no_criticals();
}

fn close(nested: &mut Nested) {
    nested.close_window();
    assert_eq!(nested.window(0).wait_exit(EXIT), Some(0));
}

/// `labels` has each of `texts`.
fn assert_shows(labels: &[String], texts: &[&str]) {
    for text in texts {
        assert!(labels.iter().any(|l| l == text), "{text:?} in {labels:?}");
    }
}

/// S18's footer: "2 takes selected", their size (the fixture's files are
/// smaller than BRIEF's: G§8.4 known differences), "Purge from disk".
fn assert_footer(labels: &[String]) {
    assert_shows(labels, &["2 takes selected", "Purge from disk"]);
    assert!(
        labels
            .iter()
            .any(|l| l.ends_with(" MB") || l.ends_with(" KB")),
        "the size: {labels:?}"
    );
}

/// The center of the widget named `name`.
fn center(nested: &mut Nested, name: &str) -> (f64, f64) {
    let regions = nested.window(0).regions(&[name]);
    let [x, y, w, h] = *regions
        .get(name)
        .unwrap_or_else(|| panic!("no {name}: {regions:?}"));
    (x + w / 2.0, y + h / 2.0)
}

/// The x of `clip`'s middle in a video row `width` wide at fit zoom, from
/// the clip list (`start`, `duration`).
fn clip_middle(nested: &Nested, project: &Path, clip: &str, width: f64) -> f64 {
    let clips = nested.cli_json(project, &["clip", "list"])["data"].clone();
    let clips = clips.as_array().cloned().unwrap_or_default();
    let frames = |c: &Value, key: &str| c[key].as_u64().unwrap_or(0) as f64;
    let total = clips
        .iter()
        .map(|c| frames(c, "start") + frames(c, "duration"))
        .fold(0.0, f64::max);
    let c = clips
        .iter()
        .find(|c| c["id"] == clip)
        .unwrap_or_else(|| panic!("no {clip}: {clips:?}"));
    let middle = frames(c, "start") + frames(c, "duration") / 2.0;
    fit_x(width, total, middle)
}

/// The x of `frames` in a time area `width` wide fit to `total` frames
/// (time-area px; G§4.5's pads around them).
fn fit_x(width: f64, total: f64, frames: f64) -> f64 {
    qrec_core::view::timeline::Viewport::fit(width, total as u64)
        .map_or(0.0, |view| view.x_of(frames))
}

/// A click, then `waitIdle`: the window's own export settles once its job
/// runs (G§3.18), so this returns while it renders.
fn click(nested: &mut Nested, name: &str) {
    press(nested, name);
    nested.window(0).wait_idle();
}

/// A click and nothing after it (S16b watches the overlays itself: its
/// `Esc` closes the panel while the slowed Smoke export runs).
fn press(nested: &mut Nested, name: &str) {
    let (x, y) = center(nested, name);
    nested.pointer().click(x, y);
}

/// Waits until the labels under `name` have one `pred` likes, then for
/// the window to settle (`waitIdle`: drawn as the labels say; a running
/// export of its own doesn't hold it, G§3.18).
fn wait_label(
    nested: &mut Nested,
    name: &str,
    what: &str,
    within: Duration,
    pred: impl Fn(&str) -> bool,
) -> Vec<String> {
    let deadline = Instant::now() + within;
    loop {
        let labels = nested.window(0).labels(name);
        if labels.iter().any(|l| pred(l)) {
            nested.window(0).wait_idle();
            return nested.window(0).labels(name);
        }
        assert!(Instant::now() < deadline, "no {what} in {labels:?}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// One playhead: the ruler's corner and the transport read the same
/// `timecode`, over the timeline's `total` (they read 00:01:21:07 and
/// 00:00:03:00 on the Smoke fixture under S06's preset, WP7 integration
/// audit).
fn assert_one_playhead(nested: &mut Nested, timecode: &str, total: &str) {
    let gui = nested.window(0);
    let corner = gui.labels("ruler");
    assert!(
        corner.contains(&timecode.to_owned()),
        "the corner: {corner:?}"
    );
    let transport = gui.labels("transport");
    assert_shows(&transport, &[timecode, &format!(" / {total}")]);
}

/// The mean spacing (px) between the bright stripes a hatch crosses along
/// row `y` of a shot from `x` over `w` px: the luminance-weighted centers
/// of the runs above the row's mean.
fn stripe_spacing(png: &Path, x: u32, y: u32, w: u32) -> f64 {
    let px = gui_support::rgb_pixels(png, [x, y, w, 1]);
    let lum: Vec<f64> = px
        .iter()
        .map(|p| 0.3 * f64::from(p[0]) + 0.59 * f64::from(p[1]) + 0.11 * f64::from(p[2]))
        .collect();
    let mean = lum.iter().sum::<f64>() / lum.len() as f64;
    let mut centers = Vec::new();
    let mut i = 0;
    while i < lum.len() {
        if lum[i] > mean {
            let start = i;
            let (mut sum, mut weight) = (0.0, 0.0);
            while i < lum.len() && lum[i] > mean {
                sum += i as f64 * (lum[i] - mean);
                weight += lum[i] - mean;
                i += 1;
            }
            // Runs cut by the row's ends would pull their center inwards.
            if start > 0 && i < lum.len() {
                centers.push(sum / weight);
            }
        } else {
            i += 1;
        }
    }
    assert!(centers.len() >= 4, "no hatch along y {y}: {centers:?}");
    (centers[centers.len() - 1] - centers[0]) / (centers.len() - 1) as f64
}

/// A link's underline runs under its descenders (Pango's `low` underline,
/// as the frames draw it; CSS's crossed the p and the g, their tails below
/// it): the widest row of ink in `rect` (logical px, and 3 px under it) is
/// the lowest, in the shot's device px at any output scale.
fn assert_underline_under_descenders(
    nested: &Nested,
    png: &Path,
    [x, y, w, h]: [f64; 4],
    what: &str,
) {
    let [x, y, w, h] = nested.opts.device([x, y, w, h + 3.0]).map(|v| v as u32);
    let px = gui_support::rgb_pixels(png, [x, y, w, h]);
    let ground = px[0];
    let ink = |p: &[u8; 3]| p.iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 40);
    let rows: Vec<usize> = px
        .chunks(w as usize)
        .map(|row| row.iter().filter(|p| ink(p)).count())
        .collect();
    let (line, widest) = rows
        .iter()
        .copied()
        .enumerate()
        .max_by_key(|(_, n)| *n)
        .expect("rows");
    assert!(
        widest as f64 > 0.8 * f64::from(w),
        "{what}: no underline in {rows:?}"
    );
    let under: usize = rows[line + 1..].iter().sum();
    assert_eq!(
        under, 0,
        "{what}: ink under its underline (row {line} of {rows:?})"
    );
}

/// How many rows of the mud bar's column `x` (window px; the shot's
/// device rows at an output scale) are the sediment's `wood`: 2 above the
/// 1 px border, as the frames draw it (3 until the WP7 integration audit,
/// the mud 15 px instead of 16).
fn sediment_rows(nested: &Nested, png: &Path, [bx, by, _, bh]: [f64; 4], x: f64) -> usize {
    let wood = gui_support::token_rgb("swamp-night", "wood");
    let [x, y, _, h] = nested.opts.rect_px([bx + x, by, 1.0, bh]);
    gui_support::rgb_pixels(png, [x, y, 1, h])
        .iter()
        .filter(|p| p.iter().zip(wood).all(|(a, b)| a.abs_diff(b) <= 6))
        .count()
}

/// The `local` summary's overlays.
fn overlays(nested: &mut Nested) -> Vec<String> {
    let local = nested.window(0).local();
    local["overlays"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o.as_str().map(str::to_owned))
        .collect()
}

/// Waits until the overlays are `want`.
fn wait_overlays(nested: &mut Nested, want: &[&str], within: Duration) {
    let deadline = Instant::now() + within;
    loop {
        let now = overlays(nested);
        if now == want {
            return;
        }
        assert!(Instant::now() < deadline, "overlays {now:?}, want {want:?}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// `qrec status --json`'s data.
fn status(nested: &Nested, project: &Path) -> Value {
    nested.cli_json(project, &["status"])["data"].clone()
}

/// The running export's percent (`qrec status`), if one runs.
fn export_percent(nested: &Nested, project: &Path) -> Option<u64> {
    let jobs = status(nested, project)["runtime"]["jobs"].clone();
    jobs.as_object()?
        .values()
        .chain(jobs.as_array().into_iter().flatten())
        .find(|j| j["kind"]["kind"] == "export" || j["kind"] == "export")
        .and_then(|j| {
            let k = &j["kind"];
            let total = k["totalFrames"].as_u64()?;
            let done: u64 = k["segDone"]
                .as_array()?
                .iter()
                .filter_map(Value::as_u64)
                .sum();
            (total > 0).then(|| 90 * done / total)
        })
}

/// Waits until an export runs at `percent` or more (`qrec status`).
fn wait_export_at(nested: &Nested, project: &Path, percent: u64, within: Duration) {
    let deadline = Instant::now() + within;
    loop {
        if export_percent(nested, project).is_some_and(|p| p >= percent) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the export never got to {percent}%: {}",
            status(nested, project)["runtime"]["jobs"]
        );
        thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until no export runs.
fn wait_export_gone(nested: &Nested, project: &Path, within: Duration) {
    let deadline = Instant::now() + within;
    loop {
        let jobs = status(nested, project)["runtime"]["jobs"].clone();
        let empty = jobs.as_object().is_none_or(|o| o.is_empty())
            && jobs.as_array().is_none_or(|a| a.is_empty());
        if empty {
            return;
        }
        assert!(Instant::now() < deadline, "the export still runs: {jobs}");
        thread::sleep(Duration::from_millis(200));
    }
}

fn exports(project: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(project.join("exports"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp4" || e == "webm"))
        .collect();
    out.sort();
    out
}

/// The takes `qrec take list` names.
fn takes(nested: &Nested, project: &Path) -> Vec<String> {
    let list = nested.cli_json(project, &["take", "list"]);
    list["data"]
        .as_array()
        .unwrap_or_else(|| panic!("take list: {list}"))
        .iter()
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect()
}

/// Opens the export panel (`Ctrl+E`, S15a's step).
fn ctrl_e(nested: &mut Nested) {
    nested.keys(&["-M", "ctrl", "-k", "e", "-m", "ctrl"]);
    nested.window(0).wait_idle();
}

/// The export panel's body where BRIEF §2.8 puts it: 440 wide, 8 px from
/// the right edge, its top at y 52 (the arrow above it from y 46).
fn assert_panel_placed(nested: &mut Nested) -> [f64; 4] {
    let scale = nested.opts.scale;
    let regions = nested.window(0).regions(&["export-body", "export-panel"]);
    let body = *regions
        .get("export-body")
        .unwrap_or_else(|| panic!("no export panel: {regions:?}"));
    assert_regions(
        &regions,
        &[
            ("export-body", [1152.0, 52.0, 440.0, body[3]]),
            ("export-panel", [1152.0, 46.0, 440.0, body[3] + 6.0]),
        ],
        &["export-body", "export-panel"],
        scale,
    );
    body
}

// ---------------------------------------------------------------- the bin

/// S14: the bin open over S06; a click on take 4's row selects it (R1)
/// and reveals its actions; the stage is pushed to (368, 100, 832, 468);
/// the rows read BRIEF §3.4 with D-18's lines; the hints are the bin's.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s14_the_bin_drawer() {
    let mut nested = Nested::start(AREA, "s14", Options::default());
    let scale = nested.opts.scale;
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    click(&mut nested, "bin-take-4");
    let gui = nested.window(0);
    let local = gui.local();
    assert_eq!(local["binSelection"], json!(["take-0004"]), "{local}");
    assert_eq!(local["focus"], "bin", "{local}");
    let regions = gui.regions(&["bin-preview", "bin-purge"]);
    assert_regions(
        &regions,
        &[
            ("region-bin", [0.0, 48.0, 352.0, 608.0]),
            ("region-stage", [352.0, 48.0, 864.0, 608.0]),
            ("preview", [368.0, 100.0, 832.0, 468.0]),
            ("transport", [368.0, 612.0, 832.0, 36.0]),
        ],
        &["region-bin", "preview", "transport"],
        scale,
    );
    assert!(regions.contains_key("bin-preview"), "take 4's actions show");
    let labels = gui.labels("region-bin");
    assert_shows(
        &labels,
        &[
            "Bin",
            "Take 9",
            "Broken",
            "Files didn't close within 10 s.",
            "Open log",
            "Take 7",
            "Recovered",
            "Recovered after Qrec closed mid-take.",
            "Take 6",
            "Too short",
            "7 frames; takes need 10.",
            "Take 4",
            "Unused",
            "Replaced by take 5.",
            "Take 2",
            "Removed from the timeline.",
            "Preview",
            "Insert at end",
            "Insert after selection",
            "Purge from disk",
        ],
    );
    assert!(
        labels.iter().any(|l| l.starts_with("5 takes")),
        "the header counts the takes: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.starts_with("00:00:51:18 · 14:12 · ")),
        "take 4's mono line: {labels:?}"
    );
    assert_eq!(
        hints(&mut nested),
        [
            "[B] Close bin",
            "[↑] [↓] Select take",
            "[Enter] Insert at end",
            "[Space] Preview",
        ]
    );
    let shot = nested.screenshot("bin");
    compare(&nested, &shot, "S14-bin-drawer.png", None, "");
    compare(
        &nested,
        &shot,
        "S14-bin-drawer.png",
        Some("352:608:0:48"),
        "-bin",
    );
    // Take 9's broken thumbnail: C19's hatch, 6 px apart across its 45°
    // stripes, so 8.49 px along a row (as S14 draws it; it was 6 along x).
    let regions = nested.window(0).regions(&["bin-thumb-9"]);
    let [x, y, w, _] = regions["bin-thumb-9"];
    let [x, y, w, _] = nested.opts.rect_px([x + 2.0, y + 10.0, w - 4.0, 1.0]);
    let spacing = stripe_spacing(&shot, x, y, w) / scale;
    assert!(
        (spacing - 6.0 * std::f64::consts::SQRT_2).abs() < 0.3,
        "the hatch's stripes are {spacing:.2} px apart along x"
    );
    // Take 9's "Open log": 12 px (51 px wide, as drawn; 55 at 13 px) with
    // its underline under the p and the g. Take 4's actions block is 78 px
    // (76 until the WP7 integration audit).
    let regions = nested
        .window(0)
        .regions(&["bin-open-log", "bin-row-actions"]);
    let link = regions["bin-open-log"];
    assert!(link[2] <= 53.0, "the bin's link is {} px wide", link[2]);
    assert_underline_under_descenders(&nested, &shot, link, "Open log");
    let actions = regions["bin-row-actions"];
    assert!(
        (actions[3] - 78.0).abs() <= 1.0,
        "take 4's actions are {} px high",
        actions[3]
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// G§3.3 ("nothing animates on start"): a bin left open in ui.json opens
/// with the window without sliding in (the first snapshot, out of the
/// placeholder state, slid it in over 240 ms); `B` then closes it with
/// the slide. Test mode animates nothing: `binSlide` is the show as asked.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn the_bin_opens_at_start_without_sliding() {
    let mut nested = Nested::start(AREA, "bin-start", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    let local = nested.window(0).local();
    assert_eq!(
        local["binSlide"],
        json!({"open": true, "animate": false}),
        "{local}"
    );
    nested.keys(&["-k", "b"]);
    nested.window(0).wait_idle();
    let local = nested.window(0).local();
    assert_eq!(
        local["binSlide"],
        json!({"open": false, "animate": true}),
        "{local}"
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// What the window starts with in `LADSPA_PATH`, which its startup empties
/// (A§8.10).
const LADSPA: &str = "/qrec-w19/ladspa";

/// The stand-in app's desktop file ([`install_opener`]).
const OPENER_DESKTOP: &str = "qrec-test-opener.desktop";

/// A§8.10: take 9's "Open log" starts the log's app with the environment
/// the window started with, not with the GPU and GStreamer variables its
/// startup set. The nested bus has no portal, so the window says so and
/// opens the file itself, through GIO; the app is a stand-in
/// ([`install_opener`]) that writes down the file it was given and the
/// environment it was started with. Every variable the window's log says
/// its startup set comes to the app as the window had it at its start
/// (`/proc/<pid>/environ`), `LADSPA_PATH` among them, or not at all where
/// the window had none.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn open_log_starts_the_app_with_the_windows_starting_environment() {
    let mut nested = Nested::start(AREA, "bin-open-log", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    let opener = install_opener(&nested);
    open(
        &mut nested,
        &project,
        launch().with_env("LADSPA_PATH", LADSPA),
    );
    click(&mut nested, "bin-open-log");
    let written = opener.join("opened.env");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !written.exists() {
        assert!(
            Instant::now() < deadline,
            "Open log started no app: {}",
            nested.window(0).gui_log()
        );
        thread::sleep(Duration::from_millis(100));
    }
    let gui = nested.window(0);
    let log = gui.gui_log();
    assert!(
        log.contains(
            "desktop: Qrec opens files itself, with the environment it started with \
             (org.freedesktop.portal.Desktop isn't activatable on the session bus)"
        ),
        "the window decides how files open: {log}"
    );
    assert!(
        log.contains(&format!("gpu: set LADSPA_PATH= (was {LADSPA})")),
        "the window's startup empties LADSPA_PATH: {log}"
    );
    let file = fs::read_to_string(opener.join("opened.file")).expect("the opened file");
    assert_eq!(
        Path::new(&file),
        project.join("takes/take-0009/recorder.log")
    );
    let started = environ(
        &fs::read(format!("/proc/{}/environ", gui.pid())).expect("the window's environment"),
    );
    let got = environ(&fs::read(&written).expect("the app's environment"));
    let shown = |value: Option<&Vec<u8>>| value.map(|v| String::from_utf8_lossy(v).into_owned());
    assert_eq!(
        shown(got.get("GIO_LAUNCHED_DESKTOP_FILE")).map(PathBuf::from),
        Some(
            nested
                .env
                .data_home()
                .join("applications")
                .join(OPENER_DESKTOP)
        ),
        "GIO started the stand-in"
    );
    assert_eq!(shown(got.get("LADSPA_PATH")).as_deref(), Some(LADSPA));
    let set: BTreeSet<&str> = log
        .lines()
        .filter_map(|line| line.split_once("gpu: set ")?.1.split_once('='))
        .map(|(key, _)| key)
        .collect();
    for key in set {
        assert!(
            got.get(key) == started.get(key),
            "{key}: the app got {:?}, the window started with {:?}",
            shown(got.get(key)),
            shown(started.get(key))
        );
    }
    assert_clean(&mut nested);
    close(&mut nested);
}

/// The app for logs and text files in `nested`'s env: `opener/open.sh` in
/// its home writes the file it was given to `opened.file`, then the
/// environment it was started with to `opened.env` (`/proc/<pid>/environ`,
/// as exec gave it; renamed into place). Its desktop file is in the env's
/// `$XDG_DATA_HOME/applications`, the defaults naming it in its
/// `$XDG_CONFIG_HOME/mimeapps.list`: GLib reads that list before the
/// system's (`/etc/xdg/mimeapps.list`, which NixOS writes from
/// `xdg.mime.defaultApplications`), so a default editor never opens here.
/// Returns the folder it writes in.
fn install_opener(nested: &Nested) -> PathBuf {
    let dir = nested.env.home().join("opener");
    fs::create_dir_all(&dir).expect("the opener's folder");
    let script = dir.join("open.sh");
    let at = dir.display();
    fs::write(
        &script,
        format!(
            "#!/bin/sh\n\
             printf '%s' \"$1\" > '{at}/opened.file'\n\
             cat /proc/$$/environ > '{at}/opened.part' && mv '{at}/opened.part' '{at}/opened.env'\n"
        ),
    )
    .expect("the opener");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod the opener");
    let apps = nested.env.data_home().join("applications");
    fs::create_dir_all(&apps).expect("the applications folder");
    let types = ["text/x-log", "text/plain", "application/octet-stream"];
    fs::write(
        apps.join(OPENER_DESKTOP),
        format!(
            "[Desktop Entry]\nType=Application\nName=Qrec test opener\nExec=\"{}\" %f\n\
             MimeType={};\n",
            script.display(),
            types.join(";")
        ),
    )
    .expect("the opener's desktop file");
    let defaults: String = types
        .iter()
        .map(|t| format!("{t}={OPENER_DESKTOP}\n"))
        .collect();
    fs::write(
        nested.env.config_home().join("mimeapps.list"),
        format!("[Default Applications]\n{defaults}"),
    )
    .expect("mimeapps.list");
    dir
}

/// A process's environment as exec gave it (`KEY=value`, NUL-separated,
/// as `/proc/<pid>/environ` has it), raw, by key.
fn environ(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    bytes
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let eq = entry.iter().position(|b| *b == b'=')?;
            let (key, value) = entry.split_at(eq);
            Some((
                String::from_utf8_lossy(key).into_owned(),
                value[1..].to_vec(),
            ))
        })
        .collect()
}

/// S14 at `QREC_TEST_SCALE=2` (G§8.4 scale runs).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s14_the_bin_drawer_at_scale_2() {
    bin_at_scale("s14-scale-2", 2.0);
}

/// S14 at `QREC_TEST_SCALE=1.5`: GTK draws at the whole scale factor 2.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s14_the_bin_drawer_at_scale_1_5() {
    bin_at_scale("s14-scale-1.5", 1.5);
}

/// S14 at `scale`: the bin and the stage it pushes where BRIEF puts them
/// (logical px, ±1 px × the scale), take 4 selected with its actions, its
/// rows' lines, and the thumbnails' (and the timeline's) strip images 72 px
/// × the window's scale factor high.
fn bin_at_scale(case: &str, scale: f64) {
    let mut nested = Nested::start(AREA, case, Options::at_scale(1600, 1000, scale));
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    click(&mut nested, "bin-take-4");
    let gui = nested.window(0);
    assert_eq!(gui.local()["binSelection"], json!(["take-0004"]));
    let regions = gui.regions(&["bin-preview"]);
    assert_regions(
        &regions,
        &[
            ("region-bin", [0.0, 48.0, 352.0, 608.0]),
            ("region-stage", [352.0, 48.0, 864.0, 608.0]),
            ("preview", [368.0, 100.0, 832.0, 468.0]),
            ("transport", [368.0, 612.0, 832.0, 36.0]),
        ],
        &["region-bin", "preview", "transport"],
        scale,
    );
    assert!(regions.contains_key("bin-preview"), "take 4's actions show");
    assert_shows(
        &gui.labels("region-bin"),
        &["Take 9", "Take 4", "Replaced by take 5.", "Insert at end"],
    );
    let want = 72 * gui_support::scale_factor(scale);
    let heights = gui_support::poll(Duration::from_secs(20), "the strip images", || {
        nested.window(0).wait_idle();
        let heights = gui_support::preview_heights(&project);
        (!heights.is_empty()).then_some(heights)
    });
    assert_eq!(
        heights,
        std::collections::BTreeSet::from([want]),
        "strip images {want} px high at scale {scale}"
    );
    let shot = nested.screenshot("bin");
    compare(&nested, &shot, "S14-bin-drawer.png", None, "");
    assert_clean(&mut nested);
    close(&mut nested);
}

/// D-37's keys and D-17's preview: `↓` moves the selection, `Shift+↓`
/// extends it (the S18 footer, no row actions); `Space` previews the
/// selected take in the Program picture with its TAKE badge (it plays),
/// and `Space` again pauses it (still previewing; the timeline doesn't
/// play); `Esc` ends it; `Enter` inserts the take at the end.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn the_bin_keys_select_preview_and_insert() {
    let mut nested = Nested::start(AREA, "bin-keys", Options::default());
    // No layer selected: the arrows are the bin's, never a nudge.
    let ui = UiState {
        canvas_mode: CanvasMode::Live,
        selected_layer: None,
        ..bin_ui()
    };
    let project = fixture(&nested, "rust-traits-talk", DesignVariant::Base, Some(ui));
    open(&mut nested, &project, launch());
    assert_eq!(
        nested.window(0).local()["binRowsAlive"],
        5,
        "the bin's 5 rows"
    );
    click(&mut nested, "bin-take-6");
    nested.keys(&["-k", "Down"]);
    nested.window(0).wait_idle();
    assert_eq!(
        nested.window(0).local()["binSelection"],
        json!(["take-0004"])
    );
    nested.keys(&["-M", "shift", "-k", "Down", "-m", "shift"]);
    let gui = nested.window(0);
    gui.wait_idle();
    assert_eq!(
        gui.local()["binSelection"],
        json!(["take-0004", "take-0002"])
    );
    assert_footer(&gui.labels("bin-footer"));
    assert!(
        !gui.regions(&["bin-preview"]).contains_key("bin-preview"),
        "no row actions with two selected"
    );
    nested.screenshot("two-selected");

    // Back to one, and Space previews it: Live switches to Program.
    nested.keys(&["-k", "Up"]);
    nested.keys(&["-k", "space"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let gui = nested.window(0);
        gui.wait_idle();
        let stage = gui.labels("region-stage");
        if stage.iter().any(|l| l == "TAKE 4") {
            break;
        }
        assert!(Instant::now() < deadline, "no TAKE badge: {stage:?}");
        thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(
        status(&nested, &project)["ui"]["canvasMode"],
        "program",
        "Live switched to Program (D-17)"
    );
    let shot = nested.screenshot("preview");
    compare(&nested, &shot, "S14-bin-drawer.png", None, "");
    assert_eq!(
        nested.window(0).local()["takePreview"],
        json!({"take": "take-0004", "playing": true})
    );
    // It plays: the player's position moves (take 4 lasts 51 s).
    let playing_at = nested.window(0).local()["playerNs"].clone();
    let deadline = Instant::now() + Duration::from_secs(10);
    while nested.window(0).local()["playerNs"] == playing_at {
        assert!(
            Instant::now() < deadline,
            "the preview doesn't play: the player stays at {playing_at}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    // Space again pauses it: the preview stays (its badge) and the player
    // holds still; the timeline doesn't play (Space stayed the bin's).
    nested.keys(&["-k", "space"]);
    let gui = nested.window(0);
    gui.wait_idle();
    let local = gui.local();
    assert_eq!(
        local["takePreview"],
        json!({"take": "take-0004", "playing": false}),
        "{local}"
    );
    assert!(
        gui.labels("region-stage").iter().any(|l| l == "TAKE 4"),
        "paused, still previewing"
    );
    let paused_at = local["playerNs"].clone();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(
        nested.window(0).local()["playerNs"],
        paused_at,
        "the player holds still"
    );
    assert_eq!(
        status(&nested, &project)["runtime"]["playing"],
        false,
        "the timeline doesn't play"
    );
    // Esc ends it (the Esc chain, G§3.8).
    nested.keys(&["-k", "Escape"]);
    let gui = nested.window(0);
    gui.wait_idle();
    assert!(
        !gui.labels("region-stage").iter().any(|l| l == "TAKE 4"),
        "Esc ended the preview"
    );
    // Enter inserts the selected take at the end.
    let before = nested.cli_json(&project, &["clip", "list"])["data"]
        .as_array()
        .map_or(0, Vec::len);
    let subscribers = nested.window(0).local()["themeSubscribers"]
        .as_u64()
        .expect("themeSubscribers");
    nested.keys(&["-k", "Return"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let clips = nested.cli_json(&project, &["clip", "list"])["data"].clone();
        let clips = clips.as_array().cloned().unwrap_or_default();
        if clips.len() == before + 1 {
            assert_eq!(clips.last().unwrap()["take"], "take-0004", "{clips:?}");
            break;
        }
        assert!(Instant::now() < deadline, "no clip added: {}", clips.len());
        thread::sleep(Duration::from_millis(200));
    }
    // The keyboard goes on from the row now at take 4's place, take 2: it
    // has the focus and the selection, and `↓` stays the bin's (every row
    // was made again and the focus left the bin with take 4's: take 9's
    // Open log had it, nothing was selected).
    let gui = nested.window(0);
    gui.wait_idle();
    let local = gui.local();
    assert_eq!(local["focus"], "bin", "{local}");
    assert_eq!(local["focusPath"][0], "bin-take-2", "{local}");
    assert_eq!(local["binSelection"], json!(["take-0002"]), "{local}");
    let playhead = status(&nested, &project)["ui"]["playhead"].clone();
    nested.keys(&["-k", "Down"]);
    nested.window(0).wait_idle();
    assert_eq!(
        nested.window(0).local()["binSelection"],
        json!(["take-0002"])
    );
    assert_eq!(
        status(&nested, &project)["ui"]["playhead"],
        playhead,
        "↓ moved the bin's selection, not the playhead"
    );
    // Take 4 left the bin: its row went, the 4 it shows are all that live
    // (nothing a row's callbacks hold keeps a row alive, G§3.12).
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let gui = nested.window(0);
        gui.wait_idle();
        let alive = gui.local()["binRowsAlive"].clone();
        if alive == 4 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{alive} bin rows alive, 4 shown: the rebuild's dropped rows live on"
        );
        thread::sleep(Duration::from_millis(200));
    }
    // Their thumbnails' theme subscriptions went with them: one fewer row,
    // one fewer subscriber (a detached one stayed in the theme's list for
    // the window's life, WP7 integration audit).
    let now = nested.window(0).local()["themeSubscribers"]
        .as_u64()
        .expect("themeSubscribers");
    assert_eq!(
        now,
        subscribers - 1,
        "theme subscribers after the rebuild: {now}, before it {subscribers}"
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// R00, R16 (D-17): a playing bin preview plays take 4, not the program:
/// the timeline keeps the program's playhead and its view (zoomed in at
/// 00:01:05:00, no auto-page to the take's frames and no scroll saved),
/// the transport reads the program, and `s` during the preview splits at
/// the program's playhead (2437), not at the take's frame.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_playing_bin_preview_leaves_the_program_playhead() {
    let mut nested = Nested::start(AREA, "bin-preview-playhead", Options::default());
    // 00:01:05:00 at the time area's left edge, past the start pad.
    let ui = UiState {
        zoom: Some(1.6),
        scroll_px: qrec_core::view::timeline::START_PAD_PX + 1950.0 * 1.6,
        ..bin_ui()
    };
    let project = fixture(&nested, "rust-traits-talk", DesignVariant::Base, Some(ui));
    open(&mut nested, &project, launch());
    click(&mut nested, "bin-take-4");
    nested.keys(&["-k", "space"]);
    // The take plays: the player's position is take 4's, from 0 (the
    // program sat at 00:01:21:07), and moves.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let gui = nested.window(0);
        let ns = gui.local()["playerNs"].as_u64().unwrap_or(0);
        let stage = gui.labels("region-stage");
        if stage.iter().any(|l| l == "TAKE 4") && (300_000_000..60_000_000_000).contains(&ns) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the preview never played: at {ns} ns, {stage:?}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    // Long enough for an auto-page and its saved scroll (300 ms).
    thread::sleep(Duration::from_millis(1500));
    nested.window(0).wait_idle();
    assert_one_playhead(&mut nested, "00:01:21:07", "00:04:06:11");
    let ui = status(&nested, &project)["ui"].clone();
    assert_eq!(
        ui["scrollPx"].as_f64(),
        Some(3128.0),
        "the view stays: {ui}"
    );
    assert_eq!(ui["playhead"], 2437, "{ui}");
    let local = nested.window(0).local();
    assert_eq!(local["playing"], true, "the take still plays: {local}");
    assert_eq!(local["programPlaying"], false, "{local}");
    // An edit key acts at the program's playhead, and ends the preview.
    nested.keys(&["-k", "s"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let clips = nested.cli_json(&project, &["clip", "list"])["data"].clone();
        let clips = clips.as_array().cloned().unwrap_or_default();
        if clips.len() == 11 {
            assert!(
                clips.iter().any(|c| c["start"] == 2437),
                "the split is at 2437: {clips:?}"
            );
            break;
        }
        assert!(Instant::now() < deadline, "no split: {clips:?}");
        thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(status(&nested, &project)["ui"]["playhead"], 2437);
    let gui = nested.window(0);
    gui.wait_idle();
    assert!(
        !gui.labels("region-stage").iter().any(|l| l == "TAKE 4"),
        "the split ended the preview"
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// R16's follow-up (G§3.10 step 8): a bin preview that takes over the
/// playing program parks its playhead at the frame the player showed, as a
/// stop does (it parked at the last once-a-second seek, up to a second
/// behind the picture); the park doesn't end the preview, and when the
/// preview ends the program comes back on that frame.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_bin_preview_parks_the_playing_program_where_it_showed() {
    let mut nested = Nested::start(
        AREA,
        "bin-preview-park",
        Options::default()
            .exclusive("the Program plays in real time while the case reads where it is"),
    );
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    click(&mut nested, "bin-take-4");
    let reply = nested
        .window(0)
        .ctl(json!({"op": "dispatch", "command": {"cmd": "play"}}));
    assert_eq!(reply["ok"], true, "{reply}");
    poll(Duration::from_secs(20), "the program to play", || {
        (nested.window(0).local()["programPlaying"] == true).then_some(())
    });
    // Its once-a-second seek moved the playhead; 400 ms after it the
    // picture is some 12 frames past it.
    poll(Duration::from_secs(10), "a once-a-second seek", || {
        (status(&nested, &project)["ui"]["playhead"] != 2437).then_some(())
    });
    thread::sleep(Duration::from_millis(400));
    // The frame a player position shows at the fixture's 30 fps (as
    // `ns_to_frame_floor`: a frame's start is rounded down to the ns).
    let frame_of = |ns: &Value| ns.as_u64().map(|ns| ((ns + 1) * 30 - 1) / 1_000_000_000);
    let shown = frame_of(&nested.window(0).local()["playerNs"]).expect("a player");
    let reply = nested
        .window(0)
        .ctl(json!({"op": "action", "id": "bin.preview"}));
    assert_eq!(reply["ok"], true, "{reply}");
    // The program plays on until the takeover's sync step parks it, a few
    // main-loop turns later: half a second at most, a second at a larger
    // scale factor (on pixman the window draws 4× the pixels a frame; 16 to
    // 18 frames at 1.5 and 2 in WP10's scale runs). Never behind the
    // picture: the bug parked at the last once-a-second seek.
    let ahead = 15 * u64::from(gui_support::scale_factor(nested.opts.scale));
    poll(Duration::from_secs(20), "the TAKE 4 badge", || {
        let gui = nested.window(0);
        gui.wait_idle();
        gui.labels("region-stage")
            .iter()
            .any(|l| l == "TAKE 4")
            .then_some(())
    });
    let now = status(&nested, &project);
    let parked = now["ui"]["playhead"].as_u64().expect("a playhead");
    assert!(
        (shown..=shown + ahead).contains(&parked),
        "parked at {parked}, the picture showed {shown} (at most {ahead} frames on): {}",
        now["ui"]
    );
    assert_eq!(now["runtime"]["playing"], false, "the program paused");
    let local = nested.window(0).local();
    assert_eq!(
        local["takePreview"],
        json!({"take": "take-0004", "playing": true}),
        "the park didn't end the preview: {local}"
    );
    assert_eq!(local["programPlaying"], false, "{local}");
    // Esc ends the preview: the program loads again on the parked frame.
    nested.keys(&["-k", "Escape"]);
    poll(
        Duration::from_secs(20),
        "the program back on its frame",
        || {
            let gui = nested.window(0);
            gui.wait_idle();
            let back = !gui.labels("region-stage").iter().any(|l| l == "TAKE 4");
            (back && frame_of(&gui.local()["playerNs"]) == Some(parked)).then_some(())
        },
    );
    assert_eq!(status(&nested, &project)["ui"]["playhead"], parked);
    assert_clean(&mut nested);
    close(&mut nested);
}

/// D-38: a bin row dragged onto the timeline inserts its take at the slot
/// it was dropped on (`ClipAdd{at: Index(k)}`): take 4 at the very start
/// (slot 1 of 11), then take 2 mid-timeline (slot 7 of 12, the insert
/// index the WP7 integration audit asked for); `LocalUi.drag` is
/// `BinInsert` meanwhile.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_bin_row_drags_onto_the_timeline() {
    let mut nested = Nested::start(AREA, "bin-drag", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    let (x, y) = center(&mut nested, "bin-take-4");
    let regions = nested.window(0).regions(&[]);
    let [tx, ty, _, th] = regions["video-row"];
    let pointer = nested.pointer();
    pointer.move_to(x, y);
    pointer.button(gui_support::pointer::BUTTON_LEFT, true);
    pointer.drag_to(x + 40.0, y + 40.0, 6);
    // Over the video row, at its very start: slot 1 of 11.
    pointer.drag_to(tx + 2.0, ty + th / 2.0, 12);
    thread::sleep(Duration::from_millis(400));
    pointer.drag_to(tx + 3.0, ty + th / 2.0, 2);
    // The shot and the drop once the timeline took the drag.
    hover_until_taken(
        &mut nested,
        (tx + 3.0, ty + th / 2.0),
        "Insert take 4 \u{b7} slot 1 of 11",
    );
    let gui = nested.window(0);
    let drag = poll(
        Duration::from_secs(10),
        "the drag over the timeline",
        || {
            let drag = gui.local()["drag"].clone();
            (drag == "binInsert").then_some(drag)
        },
    );
    nested.screenshot("over-timeline");
    nested
        .pointer()
        .button(gui_support::pointer::BUTTON_LEFT, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let clips = nested.cli_json(&project, &["clip", "list"])["data"].clone();
        let clips = clips.as_array().cloned().unwrap_or_default();
        if clips.len() == 11 {
            assert_eq!(
                clips[0]["take"], "take-0004",
                "dropped at slot 1: {clips:?}"
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no clip added ({} clips; drag was {drag})",
            clips.len()
        );
        thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(drag, "binInsert", "the drag's kind while over the timeline");
    nested.window(0).wait_idle();
    assert_eq!(nested.window(0).local()["drag"], Value::Null);

    // Mid-timeline: take 2's row dropped just right of the 7th clip's start
    // goes in there, slot 7 of 12 (`ClipAdd{at: Index(6)}`): the clips
    // before it stay before it, the rest move one on.
    let clips = nested.cli_json(&project, &["clip", "list"])["data"].clone();
    let clips = clips.as_array().cloned().unwrap_or_default();
    let ids: Vec<Value> = clips.iter().map(|c| c["id"].clone()).collect();
    let frames = |c: &Value, key: &str| c[key].as_u64().unwrap_or(0) as f64;
    let total = clips
        .iter()
        .map(|c| frames(c, "start") + frames(c, "duration"))
        .fold(0.0, f64::max);
    let regions = nested.window(0).regions(&[]);
    let [tx, ty, tw, th] = regions["video-row"];
    let boundary = tx + fit_x(tw, total, frames(&clips[6], "start"));
    let (x, y) = center(&mut nested, "bin-take-2");
    let pointer = nested.pointer();
    pointer.move_to(x, y);
    pointer.button(gui_support::pointer::BUTTON_LEFT, true);
    pointer.drag_to(x + 40.0, y + 40.0, 6);
    pointer.drag_to(boundary + 2.0, ty + th / 2.0, 12);
    thread::sleep(Duration::from_millis(400));
    pointer.drag_to(boundary + 3.0, ty + th / 2.0, 2);
    // Dropped once the timeline took the drag, as the first one.
    hover_until_taken(
        &mut nested,
        (boundary + 3.0, ty + th / 2.0),
        "Insert take 2 \u{b7} slot 7 of 12",
    );
    nested
        .pointer()
        .button(gui_support::pointer::BUTTON_LEFT, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let after = nested.cli_json(&project, &["clip", "list"])["data"].clone();
        let after = after.as_array().cloned().unwrap_or_default();
        if after.len() == 12 {
            assert_eq!(
                after[6]["take"], "take-0002",
                "dropped at slot 7: {after:?}"
            );
            let kept: Vec<Value> = after
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 6)
                .map(|(_, c)| c["id"].clone())
                .collect();
            assert_eq!(kept, ids, "the others keep their order");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no clip added mid-timeline ({} clips)",
            after.len()
        );
        thread::sleep(Duration::from_millis(200));
    }
    nested.window(0).wait_idle();
    assert_eq!(nested.window(0).local()["drag"], Value::Null);
    assert_clean(&mut nested);
    close(&mut nested);
}

/// Holds a bin drag at (`x`, `y`) until the timeline's drop target took it
/// (its tooltip reads `tip`), a pixel back and forth meanwhile. The target
/// reads the take while the drag hovers (a Wayland drag's data loads after
/// it enters), and a hover that stopped before the take loaded stays
/// refused until the drag moves again: a release then dropped nothing
/// (check-full at 1.5 and 2 under load). `LocalUi.drag` is `BinInsert`
/// from the drag's start, so it tells nothing of the target.
fn hover_until_taken(nested: &mut Nested, (x, y): (f64, f64), tip: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    for step in 0u32.. {
        let shown = nested.window(0).labels("timeline-tooltip");
        if shown.iter().any(|l| l == tip) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the timeline never took the drag ({tip}): {shown:?}"
        );
        nested.pointer().move_to(x + f64::from(step % 2), y);
        thread::sleep(Duration::from_millis(100));
    }
}

/// SPEC §7.1, D-38: a bin row dragged onto an empty timeline (S01b: its
/// page replaces the canvas) inserts its take, slot 1 of 1 (the drop
/// target was on the canvas alone, and refused every drop there).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_bin_row_drags_onto_an_empty_timeline() {
    let mut nested = Nested::start(AREA, "bin-drag-empty", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    for clip in [
        "c7f3", "c8a1", "c1b2", "c1b3", "c1b4", "c1b5", "c1b6", "c2d0", "c2d1", "c3e9",
    ] {
        let removed = nested.cli_json(&project, &["clip", "remove", clip]);
        assert_eq!(removed["ok"], true, "{removed}");
    }
    open(&mut nested, &project, launch());
    let (x, y) = center(&mut nested, "bin-take-4");
    let regions = nested.window(0).regions(&[]);
    let [ax, ay, aw, ah] = regions["time-area"];
    let (cx, cy) = (ax + aw / 2.0, ay + ah / 2.0);
    let pointer = nested.pointer();
    pointer.move_to(x, y);
    pointer.button(gui_support::pointer::BUTTON_LEFT, true);
    pointer.drag_to(x + 40.0, y + 40.0, 6);
    pointer.drag_to(cx, cy, 12);
    thread::sleep(Duration::from_millis(400));
    pointer.drag_to(cx + 1.0, cy, 2);
    let drag = nested.window(0).local()["drag"].clone();
    let over = nested.window(0).labels("region-timeline");
    nested.screenshot("over-empty-timeline");
    nested
        .pointer()
        .button(gui_support::pointer::BUTTON_LEFT, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let clips = nested.cli_json(&project, &["clip", "list"])["data"].clone();
        let clips = clips.as_array().cloned().unwrap_or_default();
        if !clips.is_empty() {
            assert_eq!(clips.len(), 1, "{clips:?}");
            assert_eq!(clips[0]["take"], "take-0004", "{clips:?}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no clip added (drag was {drag}, the timeline read {over:?})"
        );
        thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(drag, "binInsert", "the drag's kind over the empty timeline");
    assert!(
        over.iter().any(|l| l == "Insert take 4 \u{b7} slot 1 of 1"),
        "the hover's tooltip: {over:?}"
    );
    nested.window(0).wait_idle();
    assert_eq!(nested.window(0).local()["drag"], Value::Null);
    assert_clean(&mut nested);
    close(&mut nested);
}

/// S18's base: takes 2 and 4 selected in the bin (a click, `Ctrl`+click),
/// "Purge from disk" in the footer asks first (the modal over the bin);
/// confirming purges them (`TakePurge`, confirmed).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s18_purging_two_takes_from_the_bin() {
    let mut nested = Nested::start(
        AREA,
        "s18",
        Options::default()
            .exclusive("Ctrl held by a wtype for a fixed window, the click timed into it"),
    );
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    click(&mut nested, "bin-take-2");
    // Ctrl+click take 4: a held `wtype` keeps Ctrl down from 400 ms to
    // 1600 ms after it starts (`Nested::keys_held`: reaped within its
    // deadline); the click lands in between.
    let (x, y) = center(&mut nested, "bin-take-4");
    let held = nested.keys_held(&["-M", "ctrl", "-s", "1200", "-m", "ctrl"], 200);
    thread::sleep(Duration::from_millis(900));
    nested.pointer().click(x, y);
    held.wait();
    let gui = nested.window(0);
    gui.wait_idle();
    assert_eq!(
        gui.local()["binSelection"],
        json!(["take-0004", "take-0002"])
    );
    assert_footer(&gui.labels("bin-footer"));
    // "2 takes selected" in 13/600, 97 px wide as drawn (105 in
    // `body-strong` 14 until the WP7 integration audit).
    let footer = gui.regions(&["bin-footer-selected"])["bin-footer-selected"];
    assert!(
        footer[2] <= 100.0,
        "the footer's label is {} px wide",
        footer[2]
    );
    // The modal opens under the pointer that clicked Purge from disk: a 1 px
    // move has GTK pick what is on top now (the modal's scrim), so the
    // footer's button leaves its hover before the shot (in some runs GTK
    // hadn't picked again yet, and the shot caught the hover under the
    // scrim).
    let (x, y) = center(&mut nested, "bin-purge-selected");
    nested.pointer().click(x, y);
    nested.window(0).wait_idle();
    nested.pointer().move_to(x + 1.0, y);
    let gui = nested.window(0);
    gui.wait_idle();
    let labels = gui.labels("modal");
    assert_shows(
        &labels,
        &[
            "Get out of my swamp?",
            "Purge take 2 and take 4 from disk?",
            "Cancel",
            "Purge 2 takes",
        ],
    );
    let shot = nested.screenshot("modal");
    compare(&nested, &shot, "S18-destructive-modal.png", None, "");
    compare(
        &nested,
        &shot,
        "S18-destructive-modal.png",
        Some("352:608:0:48"),
        "-bin",
    );
    // WP10's shot review: the loss list's scrollbar is a 4 px
    // `border-strong` bar ending 6 px in from the well's edge (x 1026–1029;
    // it was 2 px, 1028–1029).
    assert_scroll_bar(
        &nested,
        &shot,
        1026.0,
        [990.0, 400.0, 50.0, 260.0],
        "the loss list",
    );
    assert_clean(&mut nested);
    click(&mut nested, "modal-confirm");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let all = takes(&nested, &project);
        if !all.contains(&"take-0002".to_owned()) && !all.contains(&"take-0004".to_owned()) {
            break;
        }
        assert!(Instant::now() < deadline, "not purged: {all:?}");
        thread::sleep(Duration::from_millis(200));
    }
    let gui = nested.window(0);
    gui.wait_idle();
    assert_eq!(gui.local()["binSelection"], json!([]));
    let labels = gui.labels("region-bin");
    assert!(
        labels.iter().any(|l| l.starts_with("3 takes")),
        "{labels:?}"
    );
    nested.screenshot("purged");
    assert_clean(&mut nested);
    close(&mut nested);
}

/// Waits until `qrec status`'s record phase is `phase`.
fn wait_record_phase(nested: &Nested, project: &Path, phase: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let record = status(nested, project)["runtime"]["record"].clone();
        if record["phase"] == phase {
            return;
        }
        assert!(Instant::now() < deadline, "never {phase}: {record}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// D-43: the bin's Purge from disk waits while a take records (the core
/// refuses `TakePurge` then): dimmed with the reason, a click sends
/// nothing (it sent the purge, and the core's refusal toasted "Recording
/// take 10").
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn purging_from_the_bin_waits_for_the_recording() {
    let mut nested = Nested::start(
        AREA,
        "purge-recording",
        Options::default()
            .exclusive("Ctrl held by a wtype for a fixed window, the click timed into it"),
    );
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(bin_ui()),
    );
    open(&mut nested, &project, launch());
    click(&mut nested, "bin-take-4");
    let start = nested.cli_json(&project, &["record", "start"]);
    assert_eq!(start["ok"], true, "qrec record start: {start}");
    wait_record_phase(&nested, &project, "recording");
    nested.window(0).wait_idle();
    click(&mut nested, "bin-purge");
    let toasts = nested.window(0).labels("toast-host");
    assert!(
        !toasts.iter().any(|l| l.starts_with("Recording take")),
        "the purge was sent: {toasts:?}"
    );
    assert!(overlays(&mut nested).is_empty(), "nothing to confirm");
    assert!(
        takes(&nested, &project).contains(&"take-0004".to_owned()),
        "take 4 stays"
    );
    // S18's footer waits too (R57's audit: its gate was untested). Ctrl+
    // click take 2 (Ctrl held from 400 to 1600 ms of the `wtype` run), then
    // the footer's Purge from disk.
    let (x, y) = center(&mut nested, "bin-take-2");
    let held = nested.keys_held(&["-M", "ctrl", "-s", "1200", "-m", "ctrl"], 200);
    thread::sleep(Duration::from_millis(900));
    nested.pointer().click(x, y);
    held.wait();
    nested.window(0).wait_idle();
    assert_eq!(
        nested.window(0).local()["binSelection"],
        json!(["take-0004", "take-0002"])
    );
    click(&mut nested, "bin-purge-selected");
    let toasts = nested.window(0).labels("toast-host");
    assert!(
        !toasts.iter().any(|l| l.starts_with("Recording take")),
        "the footer's purge was sent: {toasts:?}"
    );
    assert!(overlays(&mut nested).is_empty(), "nothing to confirm");
    let kept = takes(&nested, &project);
    assert!(
        ["take-0002", "take-0004"]
            .iter()
            .all(|t| kept.contains(&(*t).to_owned())),
        "takes 2 and 4 stay: {kept:?}"
    );
    let stop = nested.cli_json(&project, &["record", "stop"]);
    assert_eq!(stop["ok"], true, "qrec record stop: {stop}");
    wait_record_phase(&nested, &project, "idle");
    nested.window(0).wait_idle();
    assert_clean(&mut nested);
    close(&mut nested);
}

// ---------------------------------------------------------------- export

/// S15a: Ctrl+E opens the setup step under the Export slot (440 wide, its
/// top at y 52), MP4 and Standard, the auto name at S15a's now, the
/// summary; the hints are its own; the slot looks pressed.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s15a_export_setup() {
    let mut nested = Nested::start(AREA, "s15a", Options::default());
    let scale = nested.opts.scale;
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    open(&mut nested, &project, launch());
    ctrl_e(&mut nested);
    assert_eq!(overlays(&mut nested), ["ExportPanel(Setup)"]);
    assert_panel_placed(&mut nested);
    let gui = nested.window(0);
    let labels = gui.labels("export-panel");
    assert_shows(
        &labels,
        &[
            "Export",
            "Format",
            "MP4",
            "WebM",
            "H.264 + AAC 192 kbps · software encode (x264)",
            "Quality",
            "Draft",
            "Standard",
            "High",
            "Output",
            "Change…",
            "exports/rust-traits-talk-20261014-153012.mp4",
            "1920×1080",
            "00:04:06:11",
            "Enter",
        ],
    );
    assert_eq!(
        hints(&mut nested),
        ["[Enter] Export", "[Tab] Move focus", "[Esc] Close"]
    );
    let regions = nested.window(0).regions(&[]);
    assert_regions(&regions, &BRIEF_REGIONS, &MERGED_REGIONS, scale);
    // As S15a draws it: the content 16 px in (15 of padding after the
    // border: it was 17, everything 1 px right and down), the body 355 high.
    let body = assert_panel_placed(&mut nested);
    let parts = nested
        .window(0)
        .regions(&["export-setup", "export-output", "export-start"]);
    assert!(
        (body[3] - 355.0).abs() <= 1.0,
        "the setup is {} px high: {parts:?}",
        body[3]
    );
    let quality = nested.window(0).regions(&["export-quality"])["export-quality"];
    assert!(
        (quality[0] - 1168.0).abs() <= 1.0,
        "the content starts at x {}",
        quality[0]
    );
    let shot = nested.screenshot("setup");
    compare(&nested, &shot, "S15a-export-setup.png", None, "");
    compare(
        &nested,
        &shot,
        "S15a-export-setup.png",
        Some("456:380:1144:40"),
        "-panel",
    );
    assert_clean(&mut nested);
    // Esc closes it, nothing exported.
    nested.keys(&["-k", "Escape"]);
    nested.window(0).wait_idle();
    assert!(overlays(&mut nested).is_empty());
    assert!(exports(&project).is_empty());
    close(&mut nested);
}

/// G§3.7: a held key whose action is unavailable (`x` with no clip
/// selected: GTK delivers each auto-repeat as a press) shows one toast,
/// not one per repeat queued behind it (a "+34" chip, minutes of them).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_held_unavailable_key_toasts_once() {
    let mut nested = Nested::start(AREA, "held-key", Options::default());
    let ui = UiState {
        canvas_mode: CanvasMode::Program,
        ..UiState::default()
    };
    let project = fixture(&nested, "rust-traits-talk", DesignVariant::Base, Some(ui));
    open(&mut nested, &project, launch());
    nested.keys(&["-P", "x", "-s", "2000", "-p", "x"]);
    nested.window(0).wait_idle();
    let labels = nested.window(0).labels("toast-host");
    assert_shows(&labels, &["Select the clips to remove"]);
    assert!(
        !labels.iter().any(|l| l.starts_with('+')),
        "one toast, no queue: {labels:?}"
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// G§3.7: a toast that says what the newest one says is that toast again,
/// whatever sends it: `history.redo` with nothing to redo run 30 times
/// through the test channel's `action` op (as a button would; no key
/// repeat to filter) shows one "Nothing to redo" toast and no "+N" chip
/// (R29's audit: the held-key case above passes without the coalescing
/// since R30 swallows a held unavailable key's repeats; without it this
/// one reads "+29"). (It was `keys.help`'s "Not built yet" until WP9.)
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn the_same_toast_thirty_times_is_one() {
    let mut nested = Nested::start(AREA, "same-toast", Options::default());
    let ui = UiState {
        canvas_mode: CanvasMode::Program,
        ..UiState::default()
    };
    let project = fixture(&nested, "rust-traits-talk", DesignVariant::Base, Some(ui));
    open(&mut nested, &project, launch());
    let gui = nested.window(0);
    for _ in 0..30 {
        let reply = gui.ctl(json!({"op": "action", "id": "history.redo"}));
        assert_eq!(reply["ok"], true, "{reply}");
    }
    gui.wait_idle();
    let labels = gui.labels("toast-host");
    let titles = labels.iter().filter(|l| *l == "Nothing to redo").count();
    assert_eq!(titles, 1, "one toast: {labels:?}");
    assert!(
        !labels.iter().any(|l| l.starts_with('+')),
        "no queue: {labels:?}"
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// R53 (its audit's minor gap: nothing clicked a toast's Copy image): `p`
/// saves the frame at the playhead, and its toast's Copy image puts that
/// PNG on the clipboard: the window reads the file under the project
/// folder (the core names it relative, `frames/….png`;
/// `desktop::action_path`) and serves its exact bytes itself (GDK's
/// clipboard), read back here with `wl-paste` on the nested display. From
/// the bare relative path it read nothing (the window's working folder
/// isn't the project's). The image outlives the window: the quit hands the
/// bytes it copied to a detached `wl-copy` (`desktop::keep_copied_image`),
/// so `wl-paste` still reads them once the window is gone, though the file
/// moved away meanwhile.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_toasts_copy_image_copies_the_frame() {
    let mut nested = Nested::start(AREA, "copy-image", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    open(&mut nested, &project, launch());
    nested.keys(&["-k", "p"]);
    wait_label(
        &mut nested,
        "toast-host",
        "the frame's toast",
        Duration::from_secs(30),
        |l| l == "Copy image",
    );
    let frames: Vec<PathBuf> = fs::read_dir(project.join("frames"))
        .expect("frames/")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    assert_eq!(frames.len(), 1, "{frames:?}");
    let button = (0..2)
        .map(|n| format!("toast-action-{n}"))
        .find(|name| {
            nested
                .window(0)
                .labels(name)
                .iter()
                .any(|l| l == "Copy image")
        })
        .expect("the Copy image button");
    click(&mut nested, &button);
    let png = gui_support::poll(Duration::from_secs(15), "the clipboard's PNG", || {
        let out = run_tool(
            nested
                .nested_tool("wl-paste")
                .args(["--no-newline", "--type", "image/png"]),
            gui_support::TOOL_TIMEOUT,
        );
        (out.status.success() && out.stdout.starts_with(b"\x89PNG")).then_some(out.stdout)
    });
    let saved = fs::read(&frames[0]).expect("the frame");
    assert!(
        png == saved,
        "the clipboard isn't the saved frame ({} bytes for {})",
        png.len(),
        saved.len()
    );
    let toasts = nested.window(0).labels("toast-host");
    assert!(
        !toasts.iter().any(|l| l == "Couldn't copy the image"),
        "{toasts:?}"
    );
    assert_clean(&mut nested);
    // Moved away (to ~/Pictures, say) before the quit: the copy is the
    // bytes copied, not the file.
    fs::rename(&frames[0], project.with_file_name("moved-away.png")).expect("moved");
    close(&mut nested);
    let kept = gui_support::poll(Duration::from_secs(15), "the PNG after the quit", || {
        let out = run_tool(
            nested
                .nested_tool("wl-paste")
                .args(["--no-newline", "--type", "image/png"]),
            gui_support::TOOL_TIMEOUT,
        );
        (out.status.success() && out.stdout.starts_with(b"\x89PNG")).then_some(out.stdout)
    });
    assert!(
        kept == saved,
        "the clipboard after the quit isn't the saved frame ({} bytes for {})",
        kept.len(),
        saved.len()
    );
}

/// D-34: `Ctrl+E` on an empty timeline says why ("The timeline is empty",
/// an info toast) and opens nothing (it opened nothing, silently).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn ctrl_e_on_an_empty_timeline_says_why() {
    let mut nested = Nested::start(AREA, "empty-export", Options::default());
    let ui = UiState {
        canvas_mode: CanvasMode::Program,
        ..UiState::default()
    };
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(ui));
    for clip in ["c7f3", "c1b2", "c3e9"] {
        let removed = nested.cli_json(&project, &["clip", "remove", clip]);
        assert_eq!(removed["ok"], true, "{removed}");
    }
    open(&mut nested, &project, launch());
    ctrl_e(&mut nested);
    assert!(overlays(&mut nested).is_empty(), "no panel");
    assert_shows(
        &nested.window(0).labels("toast-host"),
        &["The timeline is empty"],
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// S15b, then a cancel: Export starts the export (Draft, to be quick); the
/// panel follows it passively (no trap: the S06 hints with the export
/// prefix), and once `qrec status` has it at 42 % or more it is shot.
/// Cancel export ends it: the panel closes and the core says so.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s15b_export_running_then_cancelled() {
    let mut nested = Nested::start(AREA, "s15b", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    open(&mut nested, &project, launch());
    export_running(&mut nested, &project, "running");
    let items = hints(&mut nested);
    assert_eq!(
        items[0], "[Esc] Close panel (export continues)",
        "{items:?}"
    );
    assert_eq!(items[1], "[Ctrl][E] Show export", "{items:?}");
    assert!(items.contains(&"[S] Split".to_owned()), "{items:?}");
    click(&mut nested, "export-cancel");
    wait_export_gone(&nested, &project, Duration::from_secs(30));
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    let gui = nested.window(0);
    gui.wait_idle();
    assert_shows(&gui.labels("toast-host"), &["Export cancelled"]);
    assert!(exports(&project).is_empty(), "nothing written");
    assert_clean(&mut nested);
    close(&mut nested);
}

/// R65: a caught panic in the Running page's clock (test mode's
/// `QREC_GUI_TEST_PANIC_ONCE`, at its first second) stops it until the
/// next snapshot starts it again, and the cancel's close stops it with no
/// dead source touched. The panel kept the dead timer's id: the clock
/// never ran again (`tick(true)` saw one), and the close removed the dead
/// id (GLib's critical, then a second caught panic, "Failed to remove
/// source").
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn the_export_clock_comes_back_after_a_caught_panic() {
    let mut nested = Nested::start(AREA, "export-clock-panic", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    let launch = launch().with_env("QREC_GUI_TEST_PANIC_ONCE", "export: the running clock");
    open(&mut nested, &project, launch);
    start_draft_export(&mut nested);
    let clock = |nested: &mut Nested| {
        let local = nested.window(0).local();
        (
            local["exportClockTicking"].as_bool(),
            local["panics"].as_u64().unwrap_or(0),
        )
    };
    gui_support::poll(Duration::from_secs(20), "the clock's panic", || {
        (clock(&mut nested).1 == 1).then_some(())
    });
    // The export's next progress snapshot starts it again.
    gui_support::poll(Duration::from_secs(20), "the clock again", || {
        (clock(&mut nested) == (Some(true), 1)).then_some(())
    });
    assert!(
        export_percent(&nested, &project).is_some(),
        "the export still runs"
    );
    // The Running page with its clock back.
    let a11y = nested.window(0).ctl(json!({"op": "a11y"}));
    assert_eq!(a11y["ok"], true, "a11y: {a11y}");
    click(&mut nested, "export-cancel");
    wait_export_gone(&nested, &project, Duration::from_secs(30));
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    nested.window(0).wait_idle();
    assert_eq!(clock(&mut nested), (Some(false), 1), "stopped, one panic");
    nested.window(0).assert_no_criticals();
    close(&mut nested);
}

/// Opens the panel, picks Draft and exports: the panel shows Running
/// (`waitIdle` while it runs: the window's own export settles once its job
/// runs, G§3.18).
fn start_draft_export(nested: &mut Nested) {
    ctrl_e(nested);
    let regions = nested.window(0).regions(&["export-quality"]);
    let [qx, qy, qw, qh] = regions["export-quality"];
    // Draft: the first of three segments.
    nested.pointer().click(qx + qw / 6.0, qy + qh / 2.0);
    nested.window(0).wait_idle();
    click(nested, "export-start");
    assert_eq!(
        overlays(nested),
        ["ExportPanel(Running)"],
        "waitIdle returned with the export running"
    );
}

/// Opens the panel, picks Draft, exports, waits for 42 %, checks the
/// running panel and shoots it as `name`.
fn export_running(nested: &mut Nested, project: &Path, name: &str) {
    start_draft_export(nested);
    wait_export_at(nested, project, 42, Duration::from_secs(300));
    let labels = wait_label(
        nested,
        "export-panel",
        "42 %",
        Duration::from_secs(20),
        |l| {
            l.strip_suffix('%')
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|p| p >= 42)
        },
    );
    assert_eq!(overlays(nested), ["ExportPanel(Running)"]);
    // 269 high, as S15b draws it (271 until the WP7 integration audit).
    let body = assert_panel_placed(nested);
    assert!(
        (body[3] - 269.0).abs() <= 1.0,
        "the running page is {} px high",
        body[3]
    );
    let gui = nested.window(0);
    let bar = gui.regions(&["export-bar"])["export-bar"];
    assert_shows(&labels, &["Exporting", "Cancel export"]);
    // The label counts the timeline's 10 clips, not the 9 render units.
    assert!(
        labels
            .iter()
            .any(|l| (l.starts_with("Rendering clip ") && l.ends_with("/10")) || l == "Stitching"),
        "{labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.ends_with(" frames") && l.contains(" / 7,391")),
        "{labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.starts_with("Exporting the timeline as it was at ")),
        "{labels:?}"
    );
    // The header slot's "42%" is `mono-sm` (JetBrains Mono 12, 7 px a
    // glyph: about 22 px for three), as S15b draws it, not the button's
    // Atkinson 14 (31 px; WP7 integration audit).
    let slot = gui.regions(&["export-slot-percent"]);
    let [_, _, w, _] = slot["export-slot-percent"];
    assert!(
        (18.0..=24.0).contains(&w),
        "the slot's percent is {w} px wide"
    );
    let local = gui.local();
    assert_ne!(
        local["focusInTopLayer"], true,
        "passive: it doesn't take the focus"
    );
    // Test mode's clock stands still: the running bar is one picture and
    // costs no frames (no tick callback, G§8.6; a moving clock animates it).
    assert_eq!(local["mudBarsTicking"], 0, "{local}");
    let shot = nested.screenshot(name);
    // The mud's sediment shows 2 px over the bar's border (at the fill,
    // 20 px in from the bar's left).
    // 2 px: 2·s device rows at an output scale s; at a fractional one the
    // compositor mixes the band's edge rows with the mud and the border.
    let s = nested.opts.scale;
    let rows = sediment_rows(nested, &shot, bar, 20.0);
    let exact = 2.0 * s;
    let range = if s.fract() == 0.0 {
        exact as usize..=exact as usize
    } else {
        exact.floor() as usize - 1..=exact.ceil() as usize
    };
    assert!(
        range.contains(&rows),
        "the sediment band: {rows} rows at scale {s}"
    );
    compare(nested, &shot, "S15b-export-running.png", None, "");
    compare(
        nested,
        &shot,
        "S15b-export-running.png",
        Some("456:340:1144:0"),
        "-panel",
    );
}

/// `r` while exporting toasts D-34's "Can't record while exporting" with
/// Show export (the toast host stays live under the passive panel).
fn show_export_toast(nested: &mut Nested) {
    nested.keys(&["-k", "r"]);
    let labels = wait_label(
        nested,
        "toast-host",
        "D-34's toast",
        Duration::from_secs(20),
        |l| l == "Can't record while exporting",
    );
    assert_shows(&labels, &["Show export"]);
}

/// D-34's Show export opens the export panel and leaves an open one as it
/// is: with the passive Running panel open, the toast's button closed it
/// (it ran the panel's toggle); with the panel closed, it opens it.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn the_show_export_toast_opens_the_panel_and_never_closes_it() {
    let mut nested = Nested::start(AREA, "show-export", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    // Each render unit starts 4 s late: the export outlasts the case's
    // presses on a loaded machine too.
    let launch = Launch {
        path: Some(fail_ffmpeg::slow_path(nested.env.root(), 4)),
        ..launch()
    };
    open(&mut nested, &project, launch);
    start_draft_export(&mut nested);
    show_export_toast(&mut nested);
    click(&mut nested, "toast-action-0");
    assert_eq!(
        overlays(&mut nested),
        ["ExportPanel(Running)"],
        "Show export left the panel open"
    );
    // Closed (`Esc`, D-49): the toast's Show export opens it again.
    nested.keys(&["-k", "Escape"]);
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    show_export_toast(&mut nested);
    click(&mut nested, "toast-action-0");
    assert_eq!(overlays(&mut nested), ["ExportPanel(Running)"]);
    assert!(
        export_percent(&nested, &project).is_some(),
        "still exporting"
    );
    click(&mut nested, "export-cancel");
    wait_export_gone(&nested, &project, Duration::from_secs(30));
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    nested.window(0).wait_idle();
    assert_clean(&mut nested);
    close(&mut nested);
}

/// S15c: the WebM setup (the AV1 switch and its caption), then a running
/// export under reduced motion (a flat mud bar); D-49: with the passive
/// panel open, `s` splits and a click on the timeline selects a clip.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s15c_webm_setup_and_the_reduced_motion_bar() {
    let mut nested = Nested::start(AREA, "s15c", Options::default());
    reduced_motion(&nested);
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    open(&mut nested, &project, launch());
    ctrl_e(&mut nested);
    let regions = nested.window(0).regions(&["export-format"]);
    let [fx, fy, fw, fh] = regions["export-format"];
    nested.pointer().click(fx + fw * 0.75, fy + fh / 2.0);
    let gui = nested.window(0);
    gui.wait_idle();
    let labels = gui.labels("export-panel");
    assert_shows(
        &labels,
        &[
            "VP9 + Opus 128 kbps · software encode",
            "Use AV1 (slower, smaller)",
            "exports/rust-traits-talk-20261014-153012.webm",
        ],
    );
    // 405 high, as the S15c board draws it: its AV1 row 12 px under the
    // caption and its caption 2 px under its title (409 until the WP7
    // integration audit).
    let body = assert_panel_placed(&mut nested);
    assert!(
        (body[3] - 405.0).abs() <= 1.0,
        "the WebM setup is {} px high",
        body[3]
    );
    let shot = nested.screenshot("webm");
    compare(
        &nested,
        &shot,
        "S15c-export-panel-frames.png",
        Some("456:420:1144:40"),
        "-webm",
    );
    // Back to MP4, then a running export with the reduced-motion bar.
    nested.pointer().click(fx + fw * 0.25, fy + fh / 2.0);
    nested.window(0).wait_idle();
    nested.keys(&["-k", "Escape"]);
    nested.window(0).wait_idle();
    export_running(&mut nested, &project, "reduced");
    // D-49: keys and clicks reach the window under the passive panel.
    let before = nested.cli_json(&project, &["clip", "list"])["data"]
        .as_array()
        .map_or(0, Vec::len);
    nested.keys(&["-k", "s"]);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let clips = nested.cli_json(&project, &["clip", "list"])["data"]
            .as_array()
            .map_or(0, Vec::len);
        if clips == before + 1 {
            break;
        }
        assert!(Instant::now() < deadline, "s didn't split: {clips}");
        thread::sleep(Duration::from_millis(200));
    }
    let regions = nested.window(0).regions(&[]);
    let [vx, vy, vw, vh] = regions["video-row"];
    let x = vx + clip_middle(&nested, &project, "c1b2", vw);
    nested.pointer().click(x, vy + vh / 2.0);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let selection = status(&nested, &project)["ui"]["selection"].clone();
        if selection == json!(["c1b2"]) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the first click didn't select c1b2: {selection}"
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(overlays(&mut nested), ["ExportPanel(Running)"]);
    // Esc closes the passive panel (the export goes on).
    nested.keys(&["-k", "Escape"]);
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    assert!(
        export_percent(&nested, &project).is_some(),
        "still exporting"
    );
    let _ = nested.cli_json(&project, &["export", "cancel"]);
    wait_export_gone(&nested, &project, Duration::from_secs(30));
    nested.window(0).wait_idle();
    assert_clean(&mut nested);
    close(&mut nested);
}

/// S16: the Smoke fixture's export from the panel ends in its Done state:
/// "Export finished", the path, the details, Open file focused; the core's
/// done toast is dropped meanwhile.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s16_export_done() {
    let mut nested = Nested::start(AREA, "s16", Options::default());
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(smoke_ui()));
    open(&mut nested, &project, launch());
    assert_one_playhead(&mut nested, "00:00:01:15", "00:00:03:00");
    ctrl_e(&mut nested);
    click(&mut nested, "export-start");
    wait_overlays(
        &mut nested,
        &["ExportPanel(Done)"],
        Duration::from_secs(120),
    );
    let gui = nested.window(0);
    gui.wait_idle();
    assert_panel_placed(&mut nested);
    let gui = nested.window(0);
    let labels = gui.labels("export-panel");
    assert_shows(
        &labels,
        &[
            "Export finished",
            "Layers! Like an onion. Your video is ready.",
            "Copy path",
            "Open folder",
            "Open file",
        ],
    );
    let written = exports(&project);
    assert_eq!(written.len(), 1, "{written:?}");
    let name = written[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        labels.iter().any(|l| *l == format!("exports/{name}")),
        "the path: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.contains("1920×1080 · 30 fps · 00:00:03:00")),
        "the details: {labels:?}"
    );
    assert!(
        gui.labels("toast-host").is_empty(),
        "the panel shows it: no toast"
    );
    assert_eq!(
        hints(&mut nested),
        ["[Enter] Open file", "[Tab] Move focus", "[Esc] Close"]
    );
    // 216 high, as S16 draws it (218 until the WP7 integration audit).
    let body = assert_panel_placed(&mut nested);
    assert!(
        (body[3] - 216.0).abs() <= 1.0,
        "the Done page is {} px high",
        body[3]
    );
    let shot = nested.screenshot("done");
    compare(&nested, &shot, "S16-export-done.png", None, "");
    compare(
        &nested,
        &shot,
        "S16-export-done.png",
        Some("456:300:1144:0"),
        "-panel",
    );
    // A CLI export while the Done page is open: the panel follows it
    // (D-49), and when it ends the panel closes and the core's toast says
    // so, as for any export not its own; its own export's Done page
    // doesn't come back (and drop that toast).
    let cli = nested.cli_json(&project, &["export", "--quality", "draft"]);
    assert_eq!(cli["ok"], true, "qrec export: {cli}");
    let second: Vec<PathBuf> = exports(&project)
        .into_iter()
        .filter(|p| *p != written[0])
        .collect();
    assert_eq!(second.len(), 1, "the CLI's export: {second:?}");
    let second = second[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    wait_overlays(&mut nested, &[], Duration::from_secs(30));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let gui = nested.window(0);
        gui.wait_idle();
        let labels = gui.labels("toast-host");
        if labels
            .iter()
            .any(|l| l.starts_with(&format!("exports/{second} · ")))
        {
            assert_shows(&labels, &["Layers! Like an onion. Your video is ready."]);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no toast for {second}: {labels:?}"
        );
        thread::sleep(Duration::from_millis(200));
    }
    assert_clean(&mut nested);
    close(&mut nested);
}

/// The names of the focused widget and its ancestors (`local`'s
/// `focusPath`), the focused one first.
fn focus_path(nested: &mut Nested) -> Vec<String> {
    let local = nested.window(0).local();
    local["focusPath"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_owned))
        .collect()
}

/// D-49 and G§3.15: Settings opened over the passive panel stays on top
/// when the panel's export ends under it: Settings keeps the focus and the
/// keys (its hints; `Esc` closes it), and only then does the Done page take
/// the trap, Open file focused. (The Done page took the trap over Settings
/// and the focus with it, while `Esc` closed Settings behind it.) Closed,
/// the Done page gives the focus back to the timeline, where it was before
/// the panel and Settings opened (it had taken it from inside Settings).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn an_export_ending_under_settings_leaves_settings_on_top() {
    let mut nested = Nested::start(AREA, "under-settings", Options::default());
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(smoke_ui()));
    // Each render unit starts 5 s late: Settings opens while it runs.
    let launch = Launch {
        path: Some(fail_ffmpeg::slow_path(nested.env.root(), 5)),
        ..launch()
    };
    open(&mut nested, &project, launch);
    // The timeline has the focus (a click on c1b2).
    let [vx, vy, vw, vh] = nested.window(0).regions(&[])["video-row"];
    let x = vx + clip_middle(&nested, &project, "c1b2", vw);
    nested.pointer().click(x, vy + vh / 2.0);
    nested.window(0).wait_idle();
    assert_eq!(nested.window(0).local()["focus"], "timeline");
    ctrl_e(&mut nested);
    press(&mut nested, "export-start");
    wait_overlays(
        &mut nested,
        &["ExportPanel(Running)"],
        Duration::from_secs(10),
    );
    nested.keys(&["-M", "ctrl", "-k", "comma", "-m", "ctrl"]);
    wait_overlays(
        &mut nested,
        &["ExportPanel(Running)", "Settings(Project)"],
        Duration::from_secs(10),
    );
    assert!(
        export_percent(&nested, &project).is_some(),
        "Settings opened while it exports"
    );
    wait_overlays(
        &mut nested,
        &["ExportPanel(Done)", "Settings(Project)"],
        Duration::from_secs(120),
    );
    nested.window(0).wait_idle();
    let path = focus_path(&mut nested);
    assert!(
        path.iter().any(|p| p == "settings") && !path.iter().any(|p| p == "export-panel"),
        "Settings keeps the focus: {path:?}"
    );
    assert_eq!(hints(&mut nested), ["[Tab] Move focus", "[Esc] Close"]);
    nested.screenshot("done-under-settings");
    // Esc closes Settings, the top overlay: the Done page is on top now.
    nested.keys(&["-k", "Escape"]);
    wait_overlays(&mut nested, &["ExportPanel(Done)"], Duration::from_secs(10));
    nested.window(0).wait_idle();
    let path = focus_path(&mut nested);
    assert_eq!(
        path.first().map(String::as_str),
        Some("export-open-file"),
        "{path:?}"
    );
    assert_eq!(
        hints(&mut nested),
        ["[Enter] Open file", "[Tab] Move focus", "[Esc] Close"]
    );
    nested.keys(&["-k", "Escape"]);
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    nested.window(0).wait_idle();
    let local = nested.window(0).local();
    assert_eq!(local["focus"], "timeline", "the focus came back: {local}");
    assert_clean(&mut nested);
    close(&mut nested);
}

/// G§3.15: the passive panel closing under Settings (its CLI export ended:
/// a foreign export's end closes it) leaves the focus in Settings, the top
/// trap (the layer gave it back to what had it before the panel opened,
/// under Settings' scrim).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_cli_export_ending_under_settings_leaves_settings_the_focus() {
    let mut nested = Nested::start(AREA, "cli-under-settings", Options::default());
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(smoke_ui()));
    // The window's host runs the CLI's export: each render unit starts 5 s
    // late, so Settings opens while it runs.
    let launch = Launch {
        path: Some(fail_ffmpeg::slow_path(nested.env.root(), 5)),
        ..launch()
    };
    open(&mut nested, &project, launch);
    let export = nested.cli_background(&project, &["export", "--quality", "draft"]);
    wait_export_at(&nested, &project, 0, Duration::from_secs(60));
    let reply = nested
        .window(0)
        .ctl(json!({"op": "action", "id": "export.panel"}));
    assert_eq!(reply["ok"], true, "{reply}");
    wait_overlays(
        &mut nested,
        &["ExportPanel(Running)"],
        Duration::from_secs(10),
    );
    nested.keys(&["-M", "ctrl", "-k", "comma", "-m", "ctrl"]);
    wait_overlays(
        &mut nested,
        &["ExportPanel(Running)", "Settings(Project)"],
        Duration::from_secs(10),
    );
    let done = reap_within(export, CLI_TIMEOUT, "qrec export");
    assert!(done.success(), "qrec export: {done}");
    wait_overlays(&mut nested, &["Settings(Project)"], Duration::from_secs(30));
    nested.window(0).wait_idle();
    let path = focus_path(&mut nested);
    assert!(
        path.iter().any(|p| p == "settings"),
        "Settings keeps the focus: {path:?}"
    );
    nested.keys(&["-k", "Escape"]);
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    nested.window(0).wait_idle();
    assert_clean(&mut nested);
    close(&mut nested);
}

/// S16b: the export from the panel, which is closed (`Esc`) before it ends:
/// the core's success toast, "<path> · <size>" with Open file and Open
/// folder (the copy WP7 changed).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s16b_the_done_toast_when_the_panel_is_closed() {
    let mut nested = Nested::start(AREA, "s16b", Options::default());
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(smoke_ui()));
    // Each render unit starts 3 s late, so the panel is closed while the
    // export runs, whatever the machine's load.
    let launch = Launch {
        path: Some(fail_ffmpeg::slow_path(nested.env.root(), 3)),
        ..launch()
    };
    open(&mut nested, &project, launch);
    assert_one_playhead(&mut nested, "00:00:01:15", "00:00:03:00");
    ctrl_e(&mut nested);
    press(&mut nested, "export-start");
    wait_overlays(
        &mut nested,
        &["ExportPanel(Running)"],
        Duration::from_secs(10),
    );
    nested.keys(&["-k", "Escape"]);
    wait_overlays(&mut nested, &[], Duration::from_secs(10));
    assert!(
        export_percent(&nested, &project).is_some(),
        "closed while it runs"
    );
    let deadline = Instant::now() + Duration::from_secs(120);
    let labels = loop {
        let gui = nested.window(0);
        gui.wait_idle();
        let labels = gui.labels("toast-host");
        if labels
            .iter()
            .any(|l| l == "Layers! Like an onion. Your video is ready.")
        {
            break labels;
        }
        assert!(Instant::now() < deadline, "no toast: {labels:?}");
        thread::sleep(Duration::from_millis(200));
    };
    assert!(overlays(&mut nested).is_empty());
    let written = exports(&project);
    assert_eq!(written.len(), 1, "{written:?}");
    let name = written[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        labels
            .iter()
            .any(|l| l.starts_with(&format!("exports/{name} · ")) && l.ends_with('B')),
        "the body: {labels:?}"
    );
    assert_shows(&labels, &["Open file", "Open folder"]);
    assert!(!labels.contains(&"Copy path".to_owned()), "{labels:?}");
    let regions = nested.window(0).regions(&["toast-host", "toast-action-0"]);
    let [x, y, w, h] = regions["toast-host"];
    assert!((y + h - 956.0).abs() <= 1.0, "{regions:?}");
    assert!((x + w / 2.0 - 800.0).abs() <= 1.0, "{regions:?}");
    // The actions' flat buttons start at the text's x (16 + 20 + 12 in),
    // their labels 8 px further, as S16b draws them (they were pulled 8 px
    // left: WP7 integration audit).
    let [ax, ..] = regions["toast-action-0"];
    assert!(
        (ax - (x + 48.0)).abs() <= 1.0,
        "Open file's button at {} in a toast at {x}",
        ax
    );
    let shot = nested.screenshot("toast");
    compare(
        &nested,
        &shot,
        "S16b-export-done-panel-closed.png",
        None,
        "",
    );
    compare(
        &nested,
        &shot,
        "S16b-export-done-panel-closed.png",
        Some("520:120:540:848"),
        "-toast",
    );
    // WP10's shot review: the toast's shadow falls over the hint bar as
    // S16b draws it (`surface` darkened, #181F13 at y 971 under the toast's
    // middle); the bar, painted after the toast's layer, cut it at y 968.
    let (sx, sy) = nested.opts.pixel_px(800.0, 971.0);
    let under = gui_support::rgb_pixels(&shot, [sx, sy, 1, 1])[0];
    let surface = gui_support::token_rgb("swamp-night", "surface");
    assert!(
        under.iter().zip(surface).all(|(a, b)| *a + 2 < b),
        "the toast's shadow over the hint bar: {under:02X?} (surface {surface:02X?})"
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// A scroll bar as S17 and S18 draw theirs: a 4 px `border-strong` bar
/// from x `x` (window px), found in `rect` (WP10's shot review).
fn assert_scroll_bar(nested: &Nested, shot: &Path, x: f64, rect: [f64; 4], what: &str) {
    let strong = gui_support::token_rgb("swamp-night", "border-strong");
    let s = nested.opts.scale;
    let [rx, ry, rw, rh] = nested.opts.rect_px(rect);
    let pixels = gui_support::rgb_pixels(shot, [rx, ry, rw, rh]);
    let columns: std::collections::BTreeSet<u32> = pixels
        .iter()
        .enumerate()
        .filter(|(_, p)| p.iter().zip(strong).all(|(a, b)| a.abs_diff(b) <= 2))
        .map(|(i, _)| rx + i as u32 % rw)
        .collect();
    let (Some(first), Some(last)) = (columns.first().copied(), columns.last().copied()) else {
        panic!("{what}: no bar");
    };
    let want = ((x * s).round() as u32, ((x + 4.0) * s).round() as u32 - 1);
    // At 1.5 the compositor spreads an edge over two device px.
    let slack = if s.fract() == 0.0 { 0 } else { 1 };
    assert!(
        first.abs_diff(want.0) <= slack && last.abs_diff(want.1) <= slack,
        "{what}'s bar at x {first}–{last}, for {}–{}: {columns:?}",
        want.0,
        want.1
    );
}

/// S17: an ffmpeg that fails the third segment (c1b2) with a VA-API
/// stderr: the failed panel names the clip, the hint, where it stopped,
/// the tail and the log; Try again sends the export again.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn s17_export_failed() {
    let mut nested = Nested::start(AREA, "s17", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    let path = fail_ffmpeg::failing_path(nested.env.root());
    let launch = Launch {
        path: Some(path),
        ..launch()
    };
    open(&mut nested, &project, launch);
    ctrl_e(&mut nested);
    click(&mut nested, "export-start");
    // While unit 3 waits for units 1 and 2, the label counts the timeline's
    // clips: the third of ten is next. Unit 3 fails once the case saw it.
    wait_label(
        &mut nested,
        "export-panel",
        "clip 3/10",
        Duration::from_secs(300),
        |l| l == "Rendering clip 3/10",
    );
    fail_ffmpeg::go(nested.env.root());
    wait_overlays(
        &mut nested,
        &["ExportPanel(Failed)"],
        Duration::from_secs(300),
    );
    let gui = nested.window(0);
    gui.wait_idle();
    assert_panel_placed(&mut nested);
    let gui = nested.window(0);
    let labels = gui.labels("export-panel");
    // Units 1 and 2 rendered (867 of 7,391 frames), unit 3 (c1b2, the
    // timeline's third clip) failed: BRIEF's lead, at 11 % (the frame's 37).
    let at = format!("Failed at {}%", fail_ffmpeg::FAILED_PERCENT);
    assert_shows(
        &labels,
        &[
            "Export failed",
            "ffmpeg stopped while rendering clip 3/10 (take 3, c1b2). Nothing was written to exports/.",
            "VA-API couldn't start on /dev/dri/renderD129. Try Settings › Recording › Encoder: x264.",
            &at,
            "Open full log",
            "Copy error",
            "Close",
            "Try again",
        ],
    );
    assert!(
        labels
            .iter()
            .any(|l| l.contains("Error opening output files: Input/output error")),
        "the stderr tail: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.starts_with(".qrec/logs/") && l.ends_with(".log")),
        "the log: {labels:?}"
    );
    assert_eq!(
        hints(&mut nested),
        ["[Enter] Try again", "[Tab] Move focus", "[Esc] Close"]
    );
    // The panel shows the failure: the core's toast is dropped (S17 draws
    // none), as the done toast is under S16's Done page.
    assert!(
        nested.window(0).labels("toast-host").is_empty(),
        "no toast over the failed panel"
    );
    assert!(exports(&project).is_empty(), "nothing written");
    // 472 high, as S17 draws it (the hint 10 px under the lead, the
    // stderr text 11 px in), and "Open full log" underlined under its
    // descenders.
    let body = assert_panel_placed(&mut nested);
    assert!(
        (body[3] - 472.0).abs() <= 1.0,
        "the Failed page is {} px high",
        body[3]
    );
    let link = nested.window(0).regions(&["export-open-log"])["export-open-log"];
    let shot = nested.screenshot("failed");
    assert_underline_under_descenders(&nested, &shot, link, "Open full log");
    compare(&nested, &shot, "S17-export-failed.png", None, "");
    compare(
        &nested,
        &shot,
        "S17-export-failed.png",
        Some("456:560:1144:40"),
        "-panel",
    );
    // WP10's shot review: the stderr well's scrollbar is the loss list's
    // 4 px `border-strong` bar, 3 px in from the well's stroke (x 1568–1571;
    // it was libadwaita's own 8 px slider at 1560–1567).
    assert_scroll_bar(
        &nested,
        &shot,
        1568.0,
        [1530.0, 240.0, 50.0, 200.0],
        "the stderr well",
    );
    assert_clean(&mut nested);
    // Try again sends the export again: it fails at unit 3 again (units 1
    // and 2 come from the segment cache), and the panel shows that failure.
    press(&mut nested, "export-retry");
    let deadline = Instant::now() + Duration::from_secs(120);
    while fail_ffmpeg::failures(nested.env.root()) < 2 {
        assert!(Instant::now() < deadline, "Try again sent no export");
        thread::sleep(Duration::from_millis(100));
    }
    wait_overlays(
        &mut nested,
        &["ExportPanel(Failed)"],
        Duration::from_secs(60),
    );
    nested.window(0).wait_idle();
    assert_shows(
        &nested.window(0).labels("export-panel"),
        &["Export failed", "Try again"],
    );
    assert_eq!(
        hints(&mut nested),
        ["[Enter] Try again", "[Tab] Move focus", "[Esc] Close"]
    );
    assert!(exports(&project).is_empty(), "nothing written");
    // Close: the panel goes.
    click(&mut nested, "export-close");
    assert!(overlays(&mut nested).is_empty());
    assert_clean(&mut nested);
    close(&mut nested);
}

/// `qrec config set <key> <value>` as a person runs it, then the window
/// applying it (WP10's follower: `settingsApplied` past the count before,
/// nothing pending) and drawing a frame after.
fn config_set_applied(nested: &mut Nested, project: &Path, key: &str, value: &str) {
    let before = nested.window(0).local()["settingsApplied"]
        .as_u64()
        .unwrap_or(0);
    let out = nested.cli(project, &["config", "set", key, value]);
    assert!(
        out.status.success(),
        "qrec config set {key} {value}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    gui_support::poll(
        Duration::from_secs(20),
        "the settings change applied",
        || {
            let local = nested.window(0).local();
            let n = local["settingsApplied"].as_u64().unwrap_or(0);
            (n > before && local["settingsPending"] == false).then_some(())
        },
    );
    nested.window(0).wait_idle();
}

/// WP9: S17's stderr well (10 lines of `mono-sm`) follows `qrec config
/// set ui.scale` at once, as the rest of the page does: its height times
/// the scale (its padding scales with the CSS), and back. It followed only
/// at the page's next refresh (G§3.14's known limit). The panel's theme
/// subscription alone sizes it once the panel is built: while each fill
/// of the page sized it too, the timeline's re-layout at a new scale
/// refilled the page first and this case passed without the subscription
/// (this round's audit); without it now the well keeps 160 px of text at
/// 1.1 in a padding that grew (177.6 px high for 193.6).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn the_failed_pages_stderr_well_follows_a_live_scale() {
    let mut nested = Nested::start(AREA, "s17-live-scale", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    let path = fail_ffmpeg::failing_path(nested.env.root());
    let launch = Launch {
        path: Some(path),
        ..launch()
    };
    open(&mut nested, &project, launch);
    ctrl_e(&mut nested);
    click(&mut nested, "export-start");
    wait_label(
        &mut nested,
        "export-panel",
        "clip 3/10",
        Duration::from_secs(300),
        |l| l == "Rendering clip 3/10",
    );
    fail_ffmpeg::go(nested.env.root());
    wait_overlays(
        &mut nested,
        &["ExportPanel(Failed)"],
        Duration::from_secs(300),
    );
    nested.window(0).wait_idle();
    let well = |nested: &mut Nested| nested.window(0).regions(&["export-stderr"])["export-stderr"];
    let at_1 = well(&mut nested);
    nested.screenshot("failed-1");
    for (scale, text) in [(1.1, "1.1"), (1.5, "1.5")] {
        config_set_applied(&mut nested, &project, "ui.scale", text);
        assert_eq!(overlays(&mut nested), ["ExportPanel(Failed)"]);
        let now = well(&mut nested);
        nested.screenshot(&format!("failed-{text}"));
        assert!(
            (now[3] - at_1[3] * scale).abs() <= 2.0,
            "the stderr well is {} high at {text} for {} at 1",
            now[3],
            at_1[3]
        );
    }
    config_set_applied(&mut nested, &project, "ui.scale", "1");
    let back = well(&mut nested);
    assert!(
        (back[3] - at_1[3]).abs() <= 1.0,
        "back at 1: {} for {}",
        back[3],
        at_1[3]
    );
    assert_clean(&mut nested);
    close(&mut nested);
}

/// A CLI export shows in the panel (Running, passive); when it ends the
/// panel closes and the core's toast says it is ready.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_cli_export_shows_running_then_the_core_toast() {
    let mut nested = Nested::start(AREA, "cli-export", Options::default());
    let project = fixture(
        &nested,
        "rust-traits-talk",
        DesignVariant::Base,
        Some(program_ui()),
    );
    open(&mut nested, &project, launch());
    let export = nested.cli_background(&project, &["export", "--quality", "draft"]);
    wait_export_at(&nested, &project, 1, Duration::from_secs(120));
    let reply = nested
        .window(0)
        .ctl(json!({"op": "action", "id": "export.panel"}));
    assert_eq!(reply["ok"], true, "{reply}");
    let gui = nested.window(0);
    gui.wait_idle();
    assert_eq!(overlays(&mut nested), ["ExportPanel(Running)"]);
    assert_shows(&nested.window(0).labels("export-panel"), &["Exporting"]);
    nested.screenshot("cli-running");
    let done = reap_within(export, CLI_TIMEOUT, "qrec export");
    assert!(done.success(), "qrec export: {done}");
    wait_overlays(&mut nested, &[], Duration::from_secs(30));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let gui = nested.window(0);
        gui.wait_idle();
        let labels = gui.labels("toast-host");
        if labels
            .iter()
            .any(|l| l == "Layers! Like an onion. Your video is ready.")
        {
            break;
        }
        assert!(Instant::now() < deadline, "no toast: {labels:?}");
        thread::sleep(Duration::from_millis(200));
    }
    nested.screenshot("cli-toast");
    assert_clean(&mut nested);
    close(&mut nested);
}

/// A file picked with "Change…" follows the Format switch: `talk.mp4`
/// reads `talk.webm` once WebM is picked, and `talk.mp4` again with MP4
/// (the export wrote WebM into talk.mp4).
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn a_picked_file_follows_the_format() {
    let mut nested = Nested::start(AREA, "picked-format", Options::default());
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(smoke_ui()));
    let videos = nested.env.empty_dir("videos");
    let picked = videos.join("talk.mp4");
    let launch = launch().with_env("QREC_GUI_TEST_SAVE_AS", &picked.display().to_string());
    open(&mut nested, &project, launch);
    ctrl_e(&mut nested);
    click(&mut nested, "export-change");
    let output = |nested: &mut Nested| nested.window(0).labels("export-output");
    let shown = output(&mut nested);
    assert!(
        shown.iter().any(|l| l.ends_with("/talk.mp4")),
        "the pick: {shown:?}"
    );
    let regions = nested.window(0).regions(&["export-format"]);
    let [fx, fy, fw, fh] = regions["export-format"];
    nested.pointer().click(fx + fw * 0.75, fy + fh / 2.0);
    nested.window(0).wait_idle();
    let shown = output(&mut nested);
    assert!(
        shown.iter().any(|l| l.ends_with("/talk.webm")),
        "WebM: {shown:?}"
    );
    nested.pointer().click(fx + fw * 0.25, fy + fh / 2.0);
    nested.window(0).wait_idle();
    let shown = output(&mut nested);
    assert!(
        shown.iter().any(|l| l.ends_with("/talk.mp4")),
        "MP4 again: {shown:?}"
    );
    nested.keys(&["-k", "Escape"]);
    nested.window(0).wait_idle();
    assert_clean(&mut nested);
    close(&mut nested);
}

/// D-24: "Change…" picks a file that exists (the test's stand-in for the
/// portal dialog): Export asks first (the Replace modal), and confirming
/// sends it again, confirmed, as the panel's own export: the file is
/// replaced and the panel ends on its Done page (the core's toast is
/// dropped). A path inside takes/ is refused with the core's message under
/// the Output field.
#[test]
#[ignore = "needs a nested compositor (sway, grim, wtype): G§8.4"]
fn d24_an_existing_file_asks_and_a_forbidden_path_says_why() {
    let mut nested = Nested::start(AREA, "d24", Options::default());
    let project = fixture(&nested, "smoke", DesignVariant::Smoke, Some(smoke_ui()));
    let elsewhere = nested.env.empty_dir("videos");
    let existing = elsewhere.join("talk-final.mp4");
    fs::write(&existing, b"an older export").expect("the existing file");
    let forbidden = project.join("takes/take-0001/out.mp4");
    let paths = format!("{}|{}", forbidden.display(), existing.display());
    let launch = launch().with_env("QREC_GUI_TEST_SAVE_AS", &paths);
    open(&mut nested, &project, launch);
    ctrl_e(&mut nested);
    // A path inside takes/: refused, said under the field.
    click(&mut nested, "export-change");
    click(&mut nested, "export-start");
    let gui = nested.window(0);
    let labels = gui.labels("export-panel");
    let error = labels
        .iter()
        .find(|l| l.starts_with("Can't export to "))
        .unwrap_or_else(|| panic!("no inline error: {labels:?}"));
    assert!(error.contains("out.mp4"), "{error}");
    assert!(
        gui.regions(&["export-output-error"])
            .contains_key("export-output-error")
    );
    assert_eq!(overlays(&mut nested), ["ExportPanel(Setup)"]);
    let shot = nested.screenshot("forbidden");
    compare(
        &nested,
        &shot,
        "S15a-export-setup.png",
        Some("456:420:1144:40"),
        "-panel",
    );
    // An existing file: the Replace modal, then the confirmed export.
    click(&mut nested, "export-change");
    click(&mut nested, "export-start");
    let gui = nested.window(0);
    let labels = gui.labels("modal");
    assert_shows(
        &labels,
        &["Replace talk-final.mp4?", "Replace file", "Cancel"],
    );
    nested.screenshot("replace");
    // Confirmed, it is still the panel's own export: Running, then its
    // Done page (not only the core's toast).
    click(&mut nested, "modal-confirm");
    wait_overlays(
        &mut nested,
        &["ExportPanel(Done)"],
        Duration::from_secs(120),
    );
    let bytes = fs::read(&existing).unwrap_or_default();
    assert!(bytes.len() > 1000, "replaced: {} bytes", bytes.len());
    wait_export_gone(&nested, &project, Duration::from_secs(60));
    assert!(exports(&project).is_empty(), "written where it was picked");
    let gui = nested.window(0);
    gui.wait_idle();
    let labels = gui.labels("export-panel");
    assert_shows(&labels, &["Export finished", "Open file"]);
    assert!(
        labels.iter().any(|l| l.ends_with("talk-final.mp4")),
        "the picked path: {labels:?}"
    );
    assert!(
        gui.labels("toast-host").is_empty(),
        "the panel shows it: no toast"
    );
    nested.screenshot("replaced-done");
    assert_clean(&mut nested);
    close(&mut nested);
}
