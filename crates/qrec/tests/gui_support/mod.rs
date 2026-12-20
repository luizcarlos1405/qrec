//! The GUI test harness (docs/GUI.md G§8.4): `qrec`'s window in a nested
//! headless sway, never on the developer's display. Or on a private Xvfb
//! with no window manager ([`x11`]): `QREC_TEST_DISPLAY=x11` picks that
//! session for every case of a run, and [`Options::x11`] for a case (the
//! `gui_x11` suite's). The helpers below speak for both unless they say
//! otherwise; on X11 the keys go through `xdotool`, the shots through
//! `ffmpeg -f x11grab`, and there is no virtual pointer yet.
//!
//! - [`Nested::start`]: a private `TestEnv` (its own `XDG_RUNTIME_DIR`
//!   under `/tmp`), a private session bus without service activation, and
//!   sway headless on one output (`HEADLESS-1`, 1600×1000 logical px @60 by
//!   default, scale `QREC_TEST_SCALE`: the mode is 1600·s × 1000·s device
//!   px). Renderer: pixman by default, with the window drawing in software
//!   (`GDK_DISABLE=gl,vulkan`: nothing opens a GPU node); `QREC_TEST_WLR=gles2`
//!   renders on the first Intel or AMD render node, chosen by vendor (node
//!   numbers swap between boots), and the window uses GL. Every GL path
//!   loads the dev shell's own Mesa, EGL and GBM pinned to it ([`mesa`]).
//!   Never an NVIDIA node.
//!   Dropping it kills the window, sway and the bus (whole process groups,
//!   by `kill(2)`), and each also dies with the test's thread
//!   (`PR_SET_PDEATHSIG`), so a test binary killed by Ctrl-C or a runner's
//!   timeout leaves none running.
//! - [`Nested::launch`]: `qrec --project <dir> -v` in test mode
//!   (`QREC_GUI_TEST=1`, the fake capture backend, the design inventory);
//!   [`Gui`] talks to its own window's test control channel (G§3.18,
//!   `qrec-gui-test-<pid>.sock`): `waitIdle`, `regions`, `hints`, `local`,
//!   `a11y`, … Its variables can't name a display or a runtime dir: the
//!   window can only reach the nested compositor.
//! - Input: [`Nested::pointer`], a virtual pointer that lives as long as it
//!   is held (headless sway has no pointer device, and one-shot clicks were
//!   lost); [`Nested::keys`], one `wtype` run per key sequence, `-s 400`
//!   first, typed only once a window has the seat's keyboard
//!   ([`Nested::hold_keyboard`]: a busy window missed a run's key);
//!   [`Nested::keys_held`], a run in the background that keeps its
//!   keyboard (and so the window active: focus rings, inline edits) for a
//!   while after its keys, for a shot taken meanwhile ([`poll`] for what
//!   the keys did, then `waitIdle`).
//! - Output: [`Nested::screenshot`] (`grim -o HEADLESS-1`) into
//!   `<repo>/tmp/gui-shots/<area>/`, with the case's logs in `logs/`: sway,
//!   the bus, each window's output, and (copied when the case ends, passed
//!   or failed) each window's own GUI log and the projects' `.qrec/logs`.
//!   Every tool run (grim, wtype, swaymsg, the CLI) has a deadline.
//! - Checks: [`assert_regions`] (BRIEF §2.1's rects, ±1 px), the `a11y`
//!   walk (launch with `a11y: true`, `GTK_A11Y=test`).
//! - Parallel runs ([`slot`]): cases run side by side (`--test-threads`
//!   above 1, every suite at once under `cargo nextest`), each in its own
//!   env, compositor, bus, sockets and projects, writing only
//!   `<shots>/<case>-…` (a second running case of the same name fails). A
//!   timing-sensitive case says [`Options::exclusive`] and runs alone.
//!
//! The `qrec` binary is the one Cargo built for this test package
//! (`CARGO_BIN_EXE_qrec`); without it the harness panics, never falling
//! back to `target/debug/qrec`.

#![allow(dead_code)]

pub mod pointer;
pub mod slot;
pub mod x11;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use qrec_shell::gpu::{VENDOR_AMD, VENDOR_INTEL, VENDOR_NVIDIA, render_nodes};
use qrec_shell::testkit::process::{self, Signal};
use qrec_shell::testkit::{TestEnv, run_tool};
use serde_json::{Value, json};

pub use pointer::VirtualPointer;
pub use x11::X11Session;

/// The variable that names the harness's Mesa ([`mesa`]): a store path,
/// set by the dev shell (`flake.nix`). `TestEnv` keeps it from what it
/// starts, as every `QREC_*`: they get [`mesa_env`]'s variables instead.
pub const TEST_MESA: &str = "QREC_TEST_MESA";

/// The Mesa every GL path of the harness loads (G§8.4): sway's gles2
/// renderer and the windows' GL. The dev shell's own (`QREC_TEST_MESA`:
/// the flake's nixpkgs, built on the glibc its sway, Xvfb and GTK use),
/// not NixOS's `/run/opengl-driver`: a process loads only a Mesa built on
/// its own glibc or an older one, and the system's nixpkgs gets ahead of
/// the flake's. The system's Mesa 26.3.2 on glibc 2.44 didn't load in the
/// dev shell's 2.42 ("librt.so.1: undefined symbol: __pointer_chk_guard,
/// version GLIBC_PRIVATE"): every GL window drew with Cairo and sway's
/// gles2 renderer didn't start. `/run/opengl-driver` (same layout) only
/// when the variable is unset: a dev env exported before it existed, or a
/// run outside the dev shell.
pub fn mesa() -> PathBuf {
    mesa_at(std::env::var_os(TEST_MESA).as_deref())
}

/// [`mesa`] for a `QREC_TEST_MESA` value: the folder it names, which must
/// be there (a store path garbage-collected since fails the case), else
/// NixOS's system drivers.
fn mesa_at(value: Option<&OsStr>) -> PathBuf {
    match value {
        Some(root) if !root.is_empty() => {
            let root = PathBuf::from(root);
            assert!(
                root.is_dir(),
                "{TEST_MESA}={}: no such folder; enter the dev shell again (G§8.4)",
                root.display()
            );
            root
        }
        _ => PathBuf::from("/run/opengl-driver"),
    }
}

/// The variables that pin a process's GL to [`mesa`] (A§8.10: never
/// NVIDIA's): glvnd's EGL loads Mesa's vendor file alone
/// (`__EGL_VENDOR_LIBRARY_FILENAMES`, never `10_nvidia.json`), and libgbm
/// (wlroots' buffer allocator, and Mesa's EGL on its GBM platform) loads
/// its backend from that Mesa's folder (`GBM_BACKENDS_PATH`): the dev
/// shell's holds `dri_gbm.so` alone, and libgbm picks a backend by the
/// render node's driver, so NVIDIA's never serves the Intel or AMD node.
pub fn mesa_env() -> [(&'static str, OsString); 2] {
    mesa_env_at(&mesa())
}

/// [`mesa_env`] for the Mesa at `mesa`.
fn mesa_env_at(mesa: &Path) -> [(&'static str, OsString); 2] {
    [
        (
            "__EGL_VENDOR_LIBRARY_FILENAMES",
            mesa.join("share/glvnd/egl_vendor.d/50_mesa.json").into(),
        ),
        ("GBM_BACKENDS_PATH", mesa.join("lib/gbm").into()),
    ]
}

/// How long one grim, wtype or swaymsg run may take.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a window may take to bind the seat's new keyboard and get its
/// focus ([`Nested::hold_keyboard`]).
pub const KEYBOARD_TIMEOUT: Duration = Duration::from_secs(20);
/// How long one CLI run may take (`record stop` finalizes a take).
pub const CLI_TIMEOUT: Duration = Duration::from_secs(120);
/// The window's text setup in test mode (`theme::fonts::Rendering`): passed
/// on to every window when the test run has it (G§3.14).
pub const FONT_RENDERING: &str = "QREC_GUI_TEST_FONT_RENDERING";
/// Variables a window can't be given ([`Launch::with_env`]): they would
/// point it at another display than the nested one, or (`XAUTHORITY`)
/// another cookie than the X11 session's (G§8.4).
pub const DISPLAY_VARS: [&str; 6] = [
    "XDG_RUNTIME_DIR",
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "GDK_BACKEND",
    "XAUTHORITY",
];

/// A CLI's extra variables ([`Nested::cli_with`]) name no display: the CLI
/// runs in the env, never on a display.
fn assert_no_display_vars(vars: &[(&str, OsString)]) {
    for (key, _) in vars {
        assert!(
            !DISPLAY_VARS.contains(key),
            "a CLI can't be given {key}: it runs in the env, with no display (G§8.4)"
        );
    }
}

/// The render node the GL runs use: the first Intel or AMD one, by its PCI
/// vendor (the node numbers aren't stable: on the dev machine NVIDIA's is
/// renderD128 on most boots and renderD129 on others). Never NVIDIA's.
pub fn gl_node() -> String {
    let nodes = render_nodes();
    nodes
        .iter()
        .find(|n| matches!(n.vendor, Some(VENDOR_INTEL | VENDOR_AMD)))
        .filter(|n| n.vendor != Some(VENDOR_NVIDIA))
        .map(|n| n.path.clone())
        .unwrap_or_else(|| {
            panic!("QREC_TEST_WLR=gles2 needs an Intel or AMD render node; found {nodes:?}")
        })
}
/// The nested output's name.
pub const OUTPUT: &str = "HEADLESS-1";

/// The `qrec` binary Cargo built for this package.
pub fn qrec_bin() -> PathBuf {
    match option_env!("CARGO_BIN_EXE_qrec") {
        Some(path) => PathBuf::from(path),
        None => panic!("CARGO_BIN_EXE_qrec isn't set: run the GUI cases with cargo test -p qrec"),
    }
}

/// The repository's root.
pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root")
}

/// The compositor's renderer. An X11 session has no compositor (and Xvfb
/// no GPU): there it is the window's, Cairo for pixman and GL on llvmpipe
/// for gles2 ([`x11`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    /// Software: nothing opens a GPU node (the default; CI).
    Pixman,
    /// `gles2` on [`gl_node`] (`QREC_TEST_WLR=gles2`).
    Gles2,
}

impl Renderer {
    fn from_env() -> Self {
        match std::env::var("QREC_TEST_WLR").as_deref() {
            Ok("gles2") => Renderer::Gles2,
            _ => Renderer::Pixman,
        }
    }
}

/// The display a case's window opens on (G§8.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    /// A nested headless sway (the default).
    Sway,
    /// A private Xvfb with no window manager ([`x11`]).
    X11,
}

impl SessionKind {
    /// `QREC_TEST_DISPLAY` ([`session_kind`]).
    fn from_env() -> Self {
        session_kind(std::env::var("QREC_TEST_DISPLAY").ok().as_deref())
    }
}

/// The session a `QREC_TEST_DISPLAY` value picks: X11 for `x11`, sway when
/// it is unset, empty, `sway` or `wayland`; anything else is a mistake,
/// and the case fails rather than run on sway.
fn session_kind(value: Option<&str>) -> SessionKind {
    match value {
        None | Some("" | "sway" | "wayland") => SessionKind::Sway,
        Some("x11") => SessionKind::X11,
        Some(other) => panic!("QREC_TEST_DISPLAY={other:?}: x11, or sway (the default)"),
    }
}

/// The nested output.
#[derive(Debug, Clone)]
pub struct Options {
    /// The output's mode in device px (logical px × `scale`). On X11 the
    /// screen's size, which the window doesn't fill: it opens at its first
    /// size (`window::first_size`), at 0,0.
    pub width: u32,
    pub height: u32,
    /// The output's scale (`QREC_TEST_SCALE`, default 1); on X11
    /// `GDK_SCALE`, 1 or 2.
    pub scale: f64,
    pub renderer: Renderer,
    /// Sway, or X11 (`QREC_TEST_DISPLAY=x11`, [`Options::x11`]).
    pub session: SessionKind,
    /// Why the case runs alone, if it does ([`Options::exclusive`]).
    pub exclusive: Option<&'static str>,
}

/// `QREC_TEST_SCALE` (default 1).
fn env_scale() -> f64 {
    std::env::var("QREC_TEST_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|s: &f64| s.is_finite() && *s > 0.0)
        .unwrap_or(1.0)
}

/// The suite-wide scale of a scale run (G§8.4): `QREC_TEST_SCALE` when it
/// is set to something other than 1. Every case's `Options::default()` and
/// `Options::size` take it.
pub fn suite_scale() -> Option<f64> {
    let scale = env_scale();
    (scale != 1.0).then_some(scale)
}

/// Where a case of `area` writes its shots and logs:
/// `<repo>/tmp/gui-shots/<area>/`, or `<repo>/tmp/gui-shots/scale/<s>/<area>/`
/// in a suite-wide scale run (WP10's audit), so the scale-1 shots of the
/// same names stay as they are.
pub fn shots_dir(area: &str) -> PathBuf {
    shots_dir_at(&repo(), area, suite_scale())
}

/// [`shots_dir`] under `repo` for a run at `scale` (`None`: scale 1).
fn shots_dir_at(repo: &Path, area: &str, scale: Option<f64>) -> PathBuf {
    let root = repo.join("tmp/gui-shots");
    match scale {
        Some(scale) => root.join("scale").join(format!("{scale}")).join(area),
        None => root.join(area),
    }
}

impl Default for Options {
    /// BRIEF's 1600×1000 logical px at `QREC_TEST_SCALE`: at 2 the mode is
    /// 3200×2000 device px, the window still 1600×1000 (a 1600×1000 mode
    /// at 2 was 800×500 logical, under the window's minimum).
    fn default() -> Self {
        Self::at_scale(1600, 1000, env_scale())
    }
}

impl Options {
    /// An output of `width`×`height` logical px at the default scale.
    pub fn size(width: u32, height: u32) -> Self {
        Self::at_scale(width, height, env_scale())
    }

    /// An output of `width`×`height` logical px at `scale`.
    pub fn at_scale(width: u32, height: u32, scale: f64) -> Self {
        Self {
            width: (f64::from(width) * scale).round() as u32,
            height: (f64::from(height) * scale).round() as u32,
            scale,
            renderer: Renderer::from_env(),
            session: SessionKind::from_env(),
            exclusive: None,
        }
    }

    /// On a private Xvfb, whatever `QREC_TEST_DISPLAY` says (the `gui_x11`
    /// suite's cases): the size is the X screen's ([`x11`]).
    pub fn x11(mut self) -> Self {
        self.session = SessionKind::X11;
        self
    }

    /// The case runs alone in a parallel run ([`slot`]): it waits for the
    /// running cases to end and none starts until it has. For the
    /// timing-sensitive cases, `why` says how: a probe of the window's own
    /// timing (frame times, main-loop stalls), a bound on how fast the
    /// window reacts, a key held for a fixed window of time, a program that
    /// plays in real time while the case reads its position.
    pub fn exclusive(mut self, why: &'static str) -> Self {
        self.exclusive = Some(why);
        self
    }

    /// The output's (or the X screen's) size in logical px.
    pub fn logical(&self) -> (f64, f64) {
        (
            f64::from(self.width) / self.scale,
            f64::from(self.height) / self.scale,
        )
    }

    /// `v` logical px in a shot's device px (× the output scale), rounded:
    /// a probe's crop at any scale (G§8.4: the cases probe in device px).
    pub fn px(&self, v: f64) -> u32 {
        (v * self.scale).round().max(0.0) as u32
    }

    /// A logical rect (x, y, w, h) in a shot's device px ([`Options::px`]).
    pub fn rect_px(&self, rect: [f64; 4]) -> [u32; 4] {
        rect.map(|v| self.px(v))
    }

    /// A logical rect (x, y, w, h) in a shot's device px, unrounded.
    pub fn device(&self, rect: [f64; 4]) -> [f64; 4] {
        rect.map(|v| v * self.scale)
    }

    /// The device pixel of a shot under the center of logical pixel (`x`,
    /// `y`): it reads that pixel's color at any scale, a 1 px rule's too
    /// (at 1.5 the compositor spreads a rule's 1.5 device px over two, the
    /// pixel under its center its own color).
    pub fn pixel_px(&self, x: f64, y: f64) -> (u32, u32) {
        let at = |v: f64| ((v + 0.5) * self.scale).floor().max(0.0) as u32;
        (at(x), at(y))
    }
}

/// A child in its own process group, killed (the whole group) on drop.
struct Group {
    child: Child,
    name: &'static str,
}

impl Group {
    /// `command` in a process group of its own, which also dies with this
    /// thread ([`process::die_with_parent`]: a killed test leaves nothing).
    fn spawn(name: &'static str, mut command: Command, log: &Path) -> Group {
        let out = fs::File::create(log).unwrap_or_else(|e| panic!("{}: {e}", log.display()));
        let err = out.try_clone().expect("clone the log");
        command
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .process_group(0);
        process::die_with_parent(&mut command);
        let child = command
            .spawn()
            .unwrap_or_else(|e| panic!("can't start {name}: {e}"));
        Group { child, name }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn signal_group(&self, signal: Signal) -> bool {
        process::signal_group(self.pid(), signal)
    }

    /// Whether it exited within `within`.
    fn exits_within(&mut self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        self.signal_group(Signal::Term);
        if self.exits_within(Duration::from_secs(3)) {
            return;
        }
        if !self.signal_group(Signal::Kill) {
            let _ = self.child.kill();
        }
        if !self.exits_within(Duration::from_secs(5)) {
            eprintln!(
                "gui_support: {} (pid {}) outlived SIGKILL (stuck in the kernel?); left behind",
                self.name,
                self.pid()
            );
        }
    }
}

/// A nested headless sway (or a private Xvfb: [`x11`]) with a private
/// environment.
pub struct Nested {
    /// The window (dropped first), if launched.
    windows: Vec<Gui>,
    /// The display: sway with its seat's keyboard and pointer, or X11.
    session: Session,
    bus: Group,
    pub env: TestEnv,
    pub opts: Options,
    /// `WAYLAND_DISPLAY` inside [`TestEnv::xdg_runtime_dir`], or the X
    /// server's `:N`.
    pub display: String,
    schemas: String,
    /// Screenshots and logs: `<repo>/tmp/gui-shots/<area>/`.
    pub shots: PathBuf,
    /// The case's name (file name prefix).
    pub case: String,
    /// The projects the case launched or ran the CLI on (their logs are
    /// kept when it ends).
    projects: RefCell<BTreeSet<PathBuf>>,
    /// The case's shots and logs, its own while it runs.
    _claim: slot::Claim,
    /// Its place in a parallel run, given back last: once the windows,
    /// sway (or Xvfb), the bus and the env are gone.
    _slot: slot::Slot,
}

/// The display a case runs on.
enum Session {
    Sway(Sway),
    X11(X11Session),
}

/// A nested headless sway and its seat.
struct Sway {
    /// The seat's keyboard for the key runs, while one lasts.
    keyboard: Rc<SeatKeyboard>,
    /// The seat's pointer, from before any window maps to the end.
    pointer: VirtualPointer,
    sway: Group,
    swaysock: PathBuf,
}

impl Sway {
    /// Starts sway on `env`'s runtime dir, its log at `log("sway")`: its
    /// display's name in the runtime dir, once its IPC socket is there
    /// and the seat's pointer exists.
    fn start(env: &TestEnv, opts: &Options, log: &dyn Fn(&str) -> PathBuf) -> (Sway, String) {
        let runtime = env.xdg_runtime_dir();
        let config = runtime.join("sway.cfg");
        fs::write(
            &config,
            format!(
                "output {OUTPUT} mode --custom {}x{}@60Hz position 0 0 scale {}\n\
                 default_border none\ndefault_floating_border none\ngaps inner 0\n\
                 gaps outer 0\nxwayland disable\nswaybg_command -\nswaynag_command -\n\
                 focus_follows_mouse no\n",
                opts.width, opts.height, opts.scale
            ),
        )
        .expect("write the sway config");
        let mut sway = env.command(Path::new("sway"));
        for key in ["SWAYSOCK", "I3SOCK", "NIRI_SOCKET"] {
            sway.env_remove(key);
        }
        sway.env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .args(["--unsupported-gpu", "-c"])
            .arg(&config);
        match opts.renderer {
            Renderer::Pixman => {
                sway.env("WLR_RENDERER", "pixman");
            }
            Renderer::Gles2 => {
                sway.env("WLR_RENDERER", "gles2")
                    .env("WLR_RENDER_DRM_DEVICE", gl_node())
                    .envs(mesa_env());
            }
        }
        let sway = Group::spawn("sway", sway, &log("sway"));

        let mut sway = sway;
        let deadline = Instant::now() + Duration::from_secs(15);
        let display = loop {
            let found = fs::read_dir(&runtime).ok().and_then(|entries| {
                entries.flatten().find_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    (name.starts_with("wayland-") && !name.ends_with(".lock")).then_some(name)
                })
            });
            if let Some(name) = found {
                break name;
            }
            assert!(
                !matches!(sway.child.try_wait(), Ok(Some(_))),
                "sway exited; see {}",
                log("sway").display()
            );
            assert!(
                Instant::now() < deadline,
                "sway didn't start; see {}",
                log("sway").display()
            );
            thread::sleep(Duration::from_millis(50));
        };
        // The display is a socket right in the private runtime dir: a
        // relative name, never a path out of it.
        assert!(
            !display.contains('/'),
            "the nested display {display:?} is a path"
        );
        let socket = runtime.join(&display);
        assert!(
            fs::metadata(&socket).is_ok_and(|m| m.file_type().is_socket())
                && socket.parent() == Some(runtime.as_path()),
            "the nested display {} isn't a socket of the private runtime dir",
            socket.display()
        );
        let swaysock = loop {
            let found = fs::read_dir(&runtime).ok().and_then(|entries| {
                entries.flatten().map(|e| e.path()).find(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("sway-ipc."))
                })
            });
            if let Some(path) = found {
                break path;
            }
            assert!(Instant::now() < deadline, "sway has no IPC socket");
            thread::sleep(Duration::from_millis(50));
        };
        // The pointer exists before any window: windows bind it at once.
        let pointer = VirtualPointer::connect(&runtime.join(&display), opts.logical());
        let sway = Sway {
            keyboard: Rc::new(SeatKeyboard::new(swaysock.clone())),
            pointer,
            sway,
            swaysock,
        };
        (sway, display)
    }
}

impl Nested {
    /// Starts sway (or Xvfb, [`Options::session`]) for case `case` of
    /// `area` (`wp0b`, …), once the case may run ([`Options::exclusive`]).
    pub fn start(area: &str, case: &str, opts: Options) -> Nested {
        let shots = shots_dir(area);
        let claim = slot::Claim::take(&slot::slot_dir(), &shots, case);
        let sharing = match opts.exclusive {
            Some(_) => slot::Sharing::Exclusive,
            None => slot::Sharing::Shared,
        };
        let slot = slot::Slot::take(&slot::slot_dir(), sharing, case, slot::SLOT_WAIT);
        let env = TestEnv::new();
        let runtime = env.xdg_runtime_dir();
        // Never the developer's session (G§8.4): a private runtime dir, never
        // a user's.
        assert!(
            !runtime.starts_with("/run/user/"),
            "the nested compositor's runtime dir {} is a user's",
            runtime.display()
        );
        if let Some(user) = std::env::var_os("XDG_RUNTIME_DIR") {
            assert_ne!(
                Path::new(&user),
                runtime,
                "the nested compositor must not share the user's runtime dir"
            );
        }
        fs::create_dir_all(shots.join("logs")).expect("create the shots folder");
        let log = |what: &str| shots.join("logs").join(format!("{case}-{what}.log"));

        let bus_conf = runtime.join("bus.conf");
        fs::write(
            &bus_conf,
            format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\"\n \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
                 <busconfig><type>session</type><listen>unix:path={}/bus</listen>\
                 <auth>EXTERNAL</auth><policy context=\"default\">\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                 <allow own=\"*\"/></policy></busconfig>\n",
                runtime.display()
            ),
        )
        .expect("write the bus config");
        let mut bus = env.command(Path::new("dbus-daemon"));
        bus.arg(format!("--config-file={}", bus_conf.display()))
            .args(["--nofork", "--nopidfile"]);
        let bus = Group::spawn("dbus-daemon", bus, &log("bus"));

        let (session, display) = match opts.session {
            SessionKind::Sway => {
                let (sway, display) = Sway::start(&env, &opts, &log);
                (Session::Sway(sway), display)
            }
            SessionKind::X11 => {
                let x11 = X11Session::start(case, (opts.width, opts.height), opts.scale, runtime);
                let display = x11.display();
                (Session::X11(x11), display)
            }
        };
        Nested {
            windows: Vec::new(),
            session,
            bus,
            env,
            opts,
            display,
            schemas: schema_dirs(),
            shots,
            case: case.to_owned(),
            projects: RefCell::new(BTreeSet::new()),
            _claim: claim,
            _slot: slot,
        }
    }

    /// The variables a window gets on top of the `TestEnv`'s (G§8.4).
    pub fn display_env(&self) -> Vec<(&'static str, OsString)> {
        let runtime = self.env.xdg_runtime_dir();
        let mut vars: Vec<(&'static str, OsString)> = match &self.session {
            Session::Sway(_) => vec![
                ("WAYLAND_DISPLAY", self.display.clone().into()),
                ("GDK_BACKEND", "wayland".into()),
            ],
            Session::X11(x11) => x11.window_env(),
        };
        vars.extend([
            ("GSETTINGS_BACKEND", "memory".into()),
            ("GSETTINGS_SCHEMA_DIR", self.schemas.clone().into()),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}/bus", runtime.display()).into(),
            ),
            ("QREC_GUI_TEST", "1".into()),
            ("QREC_FAKE_INVENTORY", "design".into()),
        ]);
        // A window's GL, if it draws with GL, goes through the harness's
        // Mesa (under pixman it doesn't: the variables change nothing).
        vars.extend(mesa_env());
        match (self.opts.renderer, &self.session) {
            // No GL at all: nothing opens a render node.
            (Renderer::Pixman, _) => vars.push(("GDK_DISABLE", "gl,vulkan".into())),
            // Xvfb has no GPU: GL in software (llvmpipe), on no render node.
            (Renderer::Gles2, Session::X11(_)) => {
                vars.push(("LIBGL_ALWAYS_SOFTWARE", "1".into()));
            }
            (Renderer::Gles2, Session::Sway(_)) => {}
        }
        // The GUI's fonts: data/fonts itself, the files every package
        // installs (G§6.3). Not the dev shell's QREC_FONT_DIR, a store copy
        // made with the dev env: after a font change it keeps the old files
        // until the shell is entered again, and check-quick runs gui_text
        // and gui_themes for that change (G§8.4). `TestEnv` drops `QREC_*`.
        vars.push(("QREC_FONT_DIR", repo().join("data/fonts").into()));
        // Another text setup for every window of the run, if the run names
        // one (G§3.14's text-rendering experiment; a case's own wins).
        if let Some(spec) = std::env::var_os(FONT_RENDERING) {
            vars.push((FONT_RENDERING, spec));
        }
        vars
    }

    /// `qrec <args>` as the CLI, in the env (no display), within
    /// [`CLI_TIMEOUT`].
    pub fn cli(&self, project: &Path, args: &[&str]) -> Output {
        self.cli_with(project, args, &[])
    }

    /// [`Nested::cli`] with `vars` on top of the env's: a headless host
    /// the CLI spawns inherits them (the fake hooks, a `PATH` with a slowed
    /// ffmpeg: WP8's takeover pages). None may name a display.
    pub fn cli_with(&self, project: &Path, args: &[&str], vars: &[(&str, OsString)]) -> Output {
        assert_no_display_vars(vars);
        self.projects.borrow_mut().insert(project.to_path_buf());
        let out = run_tool(
            self.env
                .command(&qrec_bin())
                .envs(vars.iter().map(|(key, value)| (*key, value)))
                .arg("--project")
                .arg(project)
                .args(args),
            CLI_TIMEOUT,
        );
        Output {
            status: out.status,
            stdout: out.stdout,
            stderr: out.stderr.into_bytes(),
        }
    }

    /// `qrec <args>` as the CLI in the background (a `record stop` that
    /// waits for its take, an export): its output goes to
    /// `<shots>/logs/<case>-cli.log`, it dies with the test's thread, and
    /// [`reap_within`] waits for it.
    pub fn cli_background(&self, project: &Path, args: &[&str]) -> Child {
        self.cli_background_with(project, args, &[])
    }

    /// [`Nested::cli_background`] with `vars` on top of the env's
    /// ([`Nested::cli_with`]).
    pub fn cli_background_with(
        &self,
        project: &Path,
        args: &[&str],
        vars: &[(&str, OsString)],
    ) -> Child {
        assert_no_display_vars(vars);
        self.projects.borrow_mut().insert(project.to_path_buf());
        let log = self
            .shots
            .join("logs")
            .join(format!("{}-cli.log", self.case));
        let mut out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap_or_else(|e| panic!("{}: {e}", log.display()));
        let _ = writeln!(out, "== qrec {}", args.join(" "));
        let err = out.try_clone().expect("clone the log");
        let mut command = self.env.command(&qrec_bin());
        command
            .envs(vars.iter().map(|(key, value)| (*key, value)))
            .arg("--project")
            .arg(project)
            .args(args)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        process::die_with_parent(&mut command);
        command
            .spawn()
            .unwrap_or_else(|e| panic!("can't run qrec {args:?}: {e}"))
    }

    /// `qrec <args> --json`'s reply object (the last stdout line).
    pub fn cli_json(&self, project: &Path, args: &[&str]) -> Value {
        self.cli_json_with(project, args, &[])
    }

    /// [`Nested::cli_json`] with `vars` on top of the env's
    /// ([`Nested::cli_with`]).
    pub fn cli_json_with(&self, project: &Path, args: &[&str], vars: &[(&str, OsString)]) -> Value {
        let mut all: Vec<&str> = args.to_vec();
        all.push("--json");
        let out = self.cli_with(project, &all, vars);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let last = stdout
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("{}");
        serde_json::from_str(last).unwrap_or_else(|e| {
            panic!(
                "qrec {args:?}: {e}\nstdout: {stdout}\nstderr: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })
    }

    /// Launches the window on `project` with `extra` variables (none may
    /// name a display or a runtime dir: [`DISPLAY_VARS`]).
    pub fn launch(&mut self, project: &Path, launch: Launch) -> &mut Gui {
        for (key, _) in &launch.env {
            assert!(
                !DISPLAY_VARS.contains(&key.as_str()),
                "a window can't be given {key}: it would leave the nested compositor (G§8.4)"
            );
        }
        for key in &launch.unset {
            assert!(
                !DISPLAY_VARS.contains(&key.as_str()),
                "a window keeps the nested {key} (G§8.4)"
            );
        }
        self.projects.borrow_mut().insert(project.to_path_buf());
        let n = self.windows.len();
        let suffix = if n == 0 {
            String::new()
        } else {
            format!("-{}", n + 1)
        };
        let log = self
            .shots
            .join("logs")
            .join(format!("{}-client{suffix}.log", self.case));
        let bin = launch.bin.clone().unwrap_or_else(qrec_bin);
        let mut command = match &launch.strace {
            // Every open of the window and of what it starts (G§8.6's GPU
            // probe: `scripts/gpu-opens.sh` reads the trace).
            Some(trace) => {
                let mut command = self.env.command(Path::new("strace"));
                command
                    .args(["-f", "-qq", "-e", "trace=open,openat,openat2", "-o"])
                    .arg(trace)
                    .arg("--")
                    .arg(&bin);
                command
            }
            None => self.env.command(&bin),
        };
        command.envs(self.display_env());
        if launch.session_backend {
            command.env_remove("GDK_BACKEND");
        }
        command.env("GTK_A11Y", if launch.a11y { "test" } else { "none" });
        for (key, value) in &launch.env {
            command.env(key, value);
        }
        if let Some(path) = &launch.path {
            command.env("PATH", path);
        }
        for key in &launch.unset {
            command.env_remove(key);
        }
        match &launch.bare {
            Some((cwd, args)) => {
                command.current_dir(cwd).args(args).arg("-v");
            }
            None => {
                command.arg("--project").arg(project).arg("-v");
            }
        }
        let group = Group::spawn("qrec", command, &log);
        // Traced, the window is strace's child.
        let pid = match launch.strace {
            Some(_) => poll(Duration::from_secs(10), "the traced window's pid", || {
                first_child(group.pid())
            }),
            None => group.pid(),
        };
        let gui = Gui {
            group,
            pid,
            runtime: self.env.xdg_runtime_dir(),
            log,
            state_home: self.env.state_home(),
        };
        if let Session::Sway(sway) = &self.session {
            sway.keyboard
                .windows
                .borrow_mut()
                .push(test_socket(&gui.runtime, gui.pid));
        }
        self.windows.push(gui);
        self.windows.last_mut().expect("just pushed")
    }

    /// The window launched `n`th (0: the first).
    pub fn window(&mut self, n: usize) -> &mut Gui {
        &mut self.windows[n]
    }

    /// [`Nested::window`], shared: beside another helper of the case's
    /// (`nested.x11().click(nested.gui(0), …)`).
    pub fn gui(&self, n: usize) -> &Gui {
        &self.windows[n]
    }

    /// A command for a tool on the nested display (never another: the
    /// display variables are the nested ones, `WAYLAND_SOCKET` gone). A
    /// case runs Wayland tools only through this (`wl-copy`): the test's
    /// own `XDG_RUNTIME_DIR` is the person's session. On X11 it gets the
    /// private server's `DISPLAY` and `XAUTHORITY` and no Wayland display
    /// (`xclip`, `xprop`).
    pub fn nested_tool(&self, program: &str) -> Command {
        if let Session::X11(x11) = &self.session {
            return x11.tool(program);
        }
        let mut command = Command::new(program);
        command
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env("WAYLAND_DISPLAY", &self.display)
            .env("XDG_RUNTIME_DIR", self.env.xdg_runtime_dir());
        command
    }

    /// The X11 session ([`x11`]): panics on sway.
    pub fn x11(&self) -> &X11Session {
        match &self.session {
            Session::X11(x11) => x11,
            Session::Sway(_) => panic!("{}: an X11 helper on sway (Options::x11)", self.case),
        }
    }

    /// The sway session: panics on X11, which has no such helper yet.
    fn sway(&self, what: &str) -> &Sway {
        match &self.session {
            Session::Sway(sway) => sway,
            Session::X11(_) => panic!("{}: {what} is sway's; the X11 session has none", self.case),
        }
    }

    /// A screenshot of the output (on X11 the whole screen, through
    /// x11grab): `<shots>/<case>-<name>.png`.
    pub fn screenshot(&self, name: &str) -> PathBuf {
        let path = self.shots.join(format!("{}-{name}.png", self.case));
        if let Session::X11(x11) = &self.session {
            x11.screenshot(&path);
            return path;
        }
        let out = run_tool(
            self.nested_tool("grim").args(["-o", OUTPUT]).arg(&path),
            TOOL_TIMEOUT,
        );
        assert!(out.status.success(), "grim failed: {}", out.stderr);
        path
    }

    /// One `wtype` run (one key sequence), after a 400 ms pause, typed
    /// once a window has the seat's keyboard ([`Nested::hold_keyboard`]):
    /// `keys(&["-M", "ctrl", "-k", "q", "-m", "ctrl"])`. On X11 one
    /// `xdotool` run of the same keys ([`x11::xdotool_keys`]), with no
    /// pause, once a window has the focus.
    pub fn keys(&self, args: &[&str]) {
        let _keyboard = self.hold_keyboard();
        if let Session::X11(x11) = &self.session {
            x11.type_keys(&x11::xdotool_keys(args, 0));
            return;
        }
        let out = run_tool(
            self.nested_tool("wtype").args(["-s", "400"]).args(args),
            TOOL_TIMEOUT,
        );
        assert!(
            out.status.success(),
            "wtype {args:?} failed: {}",
            out.stderr
        );
    }

    /// One `wtype` run in the background whose virtual keyboard stays
    /// `hold_ms` after its keys: the seat has a keyboard only while a
    /// `wtype` runs, so only then is the window active, with focus rings
    /// drawn and inline edits kept (G§8.4). It starts once a window has
    /// the seat's keyboard ([`Nested::hold_keyboard`], held until the run
    /// ends). Its output goes to `<shots>/logs/<case>-wtype.log`;
    /// [`HeldKeys::wait`] reaps it, and dropping it kills it. On X11 an
    /// `xdotool` run that sleeps `hold_ms` after its keys, then lets go of
    /// what it still holds down (`<case>-xdotool.log`); a run killed early
    /// lets go then.
    pub fn keys_held(&self, args: &[&str], hold_ms: u32) -> HeldKeys {
        let keyboard = self.hold_keyboard();
        let (mut command, tool, release) = match &self.session {
            Session::Sway(_) => {
                let mut command = self.nested_tool("wtype");
                command
                    .args(["-s", "400"])
                    .args(args)
                    .args(["-s", &hold_ms.to_string()]);
                (command, "wtype", None)
            }
            Session::X11(x11) => {
                let mut command = x11.tool("xdotool");
                command.args(x11::xdotool_keys(args, hold_ms));
                (command, "xdotool", x11.release(args))
            }
        };
        let log = self
            .shots
            .join("logs")
            .join(format!("{}-{tool}.log", self.case));
        let out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap_or_else(|e| panic!("{}: {e}", log.display()));
        let err = out.try_clone().expect("clone the log");
        command.stdin(Stdio::null()).stdout(out).stderr(err);
        process::die_with_parent(&mut command);
        let child = command
            .spawn()
            .unwrap_or_else(|e| panic!("run {tool}: {e}"));
        HeldKeys {
            child: Some(child),
            within: Duration::from_millis(u64::from(hold_ms)) + TOOL_TIMEOUT,
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            release,
            _keyboard: keyboard,
        }
    }

    /// A keyboard on the seat that a window has bound, with its focus:
    /// what is typed while the hold lasts reaches the window, however busy
    /// it is (G§8.4). Each `wtype` run brings the seat a keyboard of its
    /// own, and a window gets keys only once it has handled the seat's
    /// news of it: a window that stalled past a run's 400 ms pause (many
    /// cases at once) missed the run's key. So the first hold starts a
    /// `wtype` that types nothing and waits, once the seat's last keyboard
    /// is gone (the window binds a new one then, never keeps an old one),
    /// and returns once a window says it bound a keyboard since and is
    /// active (the test channel's `keyboard` op, G§3.18); a run's own
    /// keyboard joins it there. The holder goes with the last hold, so the
    /// seat has a keyboard only while a run lasts, as before.
    ///
    /// X11's core keyboard is always there and never comes as a new one:
    /// the hold only waits until a window is active, giving the newest
    /// window the focus meanwhile (GTK focuses a window it presents, but a
    /// closed window's focus goes back to the root).
    pub fn hold_keyboard(&self) -> KeyboardHold {
        let sway = match &self.session {
            Session::Sway(sway) => sway,
            Session::X11(x11) => {
                poll(
                    KEYBOARD_TIMEOUT,
                    "a window with the X server's keyboard focus",
                    || {
                        if self
                            .windows
                            .iter()
                            .any(|w| w.keyboard_state(2_000).is_some_and(|k| k.active))
                        {
                            return Some(());
                        }
                        if let Some((id, _)) = self
                            .windows
                            .iter()
                            .rev()
                            .find_map(|w| x11.toplevel(w.pid()))
                        {
                            x11.focus(id);
                        }
                        None
                    },
                );
                return KeyboardHold(None);
            }
        };
        let seat = &sway.keyboard;
        if seat.holds.get() > 0 {
            seat.holds.set(seat.holds.get() + 1);
            return KeyboardHold(Some(Rc::clone(seat)));
        }
        poll(TOOL_TIMEOUT, "the seat's last keyboard gone", || {
            (!seat_has_keyboard(&sway.swaysock)).then_some(())
        });
        let before: Vec<u64> = self
            .windows
            .iter()
            .map(|w| w.keyboard_state(10_000).map_or(0, |k| k.added))
            .collect();
        let log = self
            .shots
            .join("logs")
            .join(format!("{}-wtype.log", self.case));
        let out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap_or_else(|e| panic!("{}: {e}", log.display()));
        let err = out.try_clone().expect("clone the log");
        let mut command = self.nested_tool("wtype");
        command
            .args(["-s", "120000"])
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        process::die_with_parent(&mut command);
        *seat.holder.borrow_mut() = Some(command.spawn().expect("run wtype"));
        seat.holds.set(1);
        // Held from here: a panic below stops the holder.
        let hold = KeyboardHold(Some(Rc::clone(seat)));
        poll(
            KEYBOARD_TIMEOUT,
            "a window with the seat's new keyboard and its focus",
            || {
                if let Some(holder) = seat.holder.borrow_mut().as_mut()
                    && let Ok(Some(status)) = holder.try_wait()
                {
                    panic!("the waiting wtype exited ({status}): {}", log.display());
                }
                self.windows
                    .iter()
                    .zip(&before)
                    .any(|(w, before)| {
                        w.keyboard_state(2_000)
                            .is_some_and(|k| k.active && k.added > *before)
                    })
                    .then_some(())
            },
        );
        hold
    }

    /// A virtual pointer on the output (keep it while clicking). Sway's
    /// only: on X11 a case clicks with [`X11Session::click`].
    pub fn pointer(&mut self) -> &mut VirtualPointer {
        if let Session::Sway(sway) = &mut self.session {
            return &mut sway.pointer;
        }
        panic!(
            "{}: the X11 session has no virtual pointer yet (X11Session::click)",
            self.case
        );
    }

    /// `swaymsg <args>` (sway's only).
    pub fn swaymsg(&self, args: &[&str]) -> String {
        let out = run_tool(
            Command::new("swaymsg")
                .args(args)
                .env("SWAYSOCK", &self.sway("swaymsg").swaysock),
            TOOL_TIMEOUT,
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// The Qrec window's rect as sway lays it out (x, y, w, h). On X11 the
    /// first window's X window, in logical px (GTK's frame around the
    /// editor included).
    pub fn window_rect(&self) -> Option<[f64; 4]> {
        if let Session::X11(x11) = &self.session {
            let s = f64::from(x11.scale());
            return self
                .windows
                .iter()
                .find_map(|w| x11.toplevel(w.pid()))
                .map(|(_, rect)| rect.map(|v| f64::from(v) / s));
        }
        let tree: Value = serde_json::from_str(&self.swaymsg(&["-t", "get_tree"])).ok()?;
        fn find(node: &Value) -> Option<[f64; 4]> {
            if node["app_id"] == "com.rsensato.qrec" {
                let r = &node["rect"];
                return Some([
                    r["x"].as_f64()?,
                    r["y"].as_f64()?,
                    r["width"].as_f64()?,
                    r["height"].as_f64()?,
                ]);
            }
            for key in ["nodes", "floating_nodes"] {
                for child in node[key].as_array().into_iter().flatten() {
                    if let Some(rect) = find(child) {
                        return Some(rect);
                    }
                }
            }
            None
        }
        find(&tree)
    }

    /// Closes the focused window the way the compositor would. On X11 as
    /// a window manager would (`WM_DELETE_WINDOW`): the window with the
    /// focus, else the newest one still mapped.
    pub fn close_window(&self) {
        let Session::X11(x11) = &self.session else {
            self.swaymsg(&["kill"]);
            return;
        };
        let ours: Vec<u32> = self
            .windows
            .iter()
            .filter_map(|w| x11.toplevel(w.pid()).map(|(id, _)| id))
            .collect();
        let focused = x11.focused();
        match ours.iter().find(|id| Some(**id) == focused).or(ours.last()) {
            Some(&id) => x11.close(id),
            None => eprintln!("gui_support: {}: no window to close", self.case),
        }
    }

    /// The main-loop probe's lines (G§8.6: the window launched with
    /// `QREC_GUI_PROBE=1`) in window `n`'s GUI log, kept as
    /// `<shots>/<case>-main-loop-<renderer>.txt`, and its stalls (a tick of
    /// its 10 ms timeout over 50 ms late, `probe::Stall`'s lines). It
    /// checks that the probe ran; which stalls fail a run is the case's
    /// call (the smoke's, from the test channel's `probe` op: those after
    /// the window first settled, under `QREC_TEST_WLR=gles2` only, G§8.5).
    pub fn check_main_loop(&self, n: usize) -> Vec<String> {
        let log = self.windows[n].gui_log();
        let lines: Vec<&str> = log
            .lines()
            .filter(|l| l.contains("main-loop probe:"))
            .collect();
        assert!(
            lines.iter().any(|l| l.contains("main-loop probe: on")),
            "the main-loop probe didn't run (QREC_GUI_PROBE=1): {lines:#?}"
        );
        let renderer = match self.opts.renderer {
            Renderer::Pixman => "pixman",
            Renderer::Gles2 => "gles2",
        };
        let record = self
            .shots
            .join(format!("{}-main-loop-{renderer}.txt", self.case));
        fs::write(&record, lines.join("\n") + "\n").expect("the main-loop record");
        lines
            .iter()
            .filter(|l| l.contains("main-loop probe: a stall of "))
            .map(|l| (*l).to_owned())
            .collect()
    }
}

impl Drop for Nested {
    fn drop(&mut self) {
        // The windows first (they exit and flush their logs), then sway (or
        // Xvfb) and the bus (field order), and the env last: its logs are
        // copied before it goes.
        self.windows.clear();
        self.keep_logs();
    }
}

impl Nested {
    /// Copies the case's logs out of the env (deleted with it), whether
    /// the case passed or failed: each window's own GUI log and the
    /// projects' `.qrec/logs` (headless hosts, recorders, previews,
    /// exports), and the X server's (deleted with it), into
    /// `<shots>/logs/<case>-…`. Errors are ignored: this runs while a
    /// failed case unwinds.
    fn keep_logs(&self) {
        let logs = self.shots.join("logs");
        if let Session::X11(x11) = &self.session {
            let _ = fs::copy(x11.log(), logs.join(format!("{}-xvfb.log", self.case)));
        }
        let gui = self.env.state_home().join("qrec");
        for entry in fs::read_dir(&gui).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("gui-") && name.contains(".log") {
                let _ = fs::copy(entry.path(), logs.join(format!("{}-{name}", self.case)));
            }
        }
        for project in self.projects.borrow().iter() {
            let label = project.file_name().map_or_else(
                || "project".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            let dir = project.join(".qrec/logs");
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let _ = fs::copy(
                    entry.path(),
                    logs.join(format!("{}-{label}-{name}", self.case)),
                );
            }
        }
    }
}

/// A `wtype` run holding its keyboard ([`Nested::keys_held`]), or X11's
/// `xdotool` run.
pub struct HeldKeys {
    child: Option<Child>,
    /// Its hold plus a tool's deadline.
    within: Duration,
    args: Vec<String>,
    /// X11's: lets go of the keys the run presses, if it is killed first
    /// (the server keeps a key down until told, and repeats it).
    release: Option<Command>,
    /// The seat's keyboard, held until the run is reaped or killed.
    _keyboard: KeyboardHold,
}

/// The seat's keyboard for the key runs ([`Nested::hold_keyboard`]): a
/// `wtype` that types nothing and waits, while a run holds it.
struct SeatKeyboard {
    holder: RefCell<Option<Child>>,
    holds: Cell<usize>,
    /// Sway's IPC socket (its inputs).
    swaysock: PathBuf,
    /// Each window's test channel.
    windows: RefCell<Vec<PathBuf>>,
}

impl SeatKeyboard {
    fn new(swaysock: PathBuf) -> Self {
        Self {
            holder: RefCell::new(None),
            holds: Cell::new(0),
            swaysock,
            windows: RefCell::new(Vec::new()),
        }
    }

    /// Stops the holder, then waits (a tool's deadline) until the
    /// compositor has no keyboard left and no window is still active or
    /// holds a keyboard: the case goes on with the windows past the
    /// keyboard's going, as when a run's own keyboard went with its keys.
    /// (The holder goes after the run, and a compositor busy compositing a
    /// scaled Live picture handled its end late: a click meanwhile started
    /// S22's capture in a window still active, or still holding the
    /// keyboard GTK drops after the focus, and the capture ended as the
    /// focus left.)
    fn stop(&self) {
        let Some(mut holder) = self.holder.borrow_mut().take() else {
            return;
        };
        let _ = holder.kill();
        let _ = holder.wait();
        // A case that failed goes no further (and a tool's panic in this
        // drop would abort the run).
        if thread::panicking() {
            return;
        }
        let deadline = Instant::now() + TOOL_TIMEOUT;
        while Instant::now() < deadline
            && (seat_has_keyboard(&self.swaysock)
                || self
                    .windows
                    .borrow()
                    .iter()
                    .any(|w| keyboard_state(w, 2_000).is_some_and(|k| k.active || k.keyboards > 0)))
        {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for SeatKeyboard {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A hold on the seat's keyboard; the last one dropped stops its holder.
/// X11's holds nothing: its keyboard is always there.
pub struct KeyboardHold(Option<Rc<SeatKeyboard>>);

impl Drop for KeyboardHold {
    fn drop(&mut self) {
        let Some(seat) = &self.0 else {
            return;
        };
        let left = seat.holds.get().saturating_sub(1);
        seat.holds.set(left);
        if left == 0 {
            seat.stop();
        }
    }
}

/// The test channel's `keyboard` op (G§3.18).
#[derive(Debug, Clone, Copy)]
struct KeyboardState {
    /// The window has the keyboard's focus.
    active: bool,
    /// The keyboards GTK has bound now.
    keyboards: u64,
    /// How many keyboards it has bound so far.
    added: u64,
}

/// The window `pid`'s test channel in the runtime dir `runtime`.
fn test_socket(runtime: &Path, pid: u32) -> PathBuf {
    runtime.join(format!("qrec-gui-test-{pid}.sock"))
}

/// The `keyboard` op's reply from the window at `socket` within `wait_ms`,
/// or `None` when it doesn't answer (gone, not listening yet, or stalled
/// past it).
fn keyboard_state(socket: &Path, wait_ms: u64) -> Option<KeyboardState> {
    let stream = UnixStream::connect(socket).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(wait_ms + 1_000)))
        .ok()?;
    let mut writer = stream.try_clone().ok()?;
    writeln!(
        writer,
        "{}",
        json!({"op": "keyboard", "timeoutMs": wait_ms})
    )
    .ok()?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).ok()?;
    let reply: Value = serde_json::from_str(line.trim()).ok()?;
    Some(KeyboardState {
        active: reply["active"] == true,
        keyboards: reply["keyboards"].as_u64()?,
        added: reply["keyboardsAdded"].as_u64()?,
    })
}

/// Whether the compositor at `swaysock` has a keyboard on the seat.
fn seat_has_keyboard(swaysock: &Path) -> bool {
    let out = run_tool(
        Command::new("swaymsg")
            .args(["-t", "get_inputs", "-r"])
            .env("SWAYSOCK", swaysock),
        TOOL_TIMEOUT,
    );
    let inputs: Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap_or_default();
    inputs
        .as_array()
        .is_some_and(|all| all.iter().any(|i| i["type"] == "keyboard"))
}

impl HeldKeys {
    /// Waits for the run to end (its keys typed and its hold over) and
    /// checks it succeeded.
    pub fn wait(mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let deadline = Instant::now() + self.within;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    assert!(status.success(), "wtype {:?} failed: {status}", self.args);
                    return;
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("wtype {:?} never exited", self.args);
                }
            }
        }
    }
}

impl Drop for HeldKeys {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take()
            && matches!(child.try_wait(), Ok(None))
        {
            let _ = child.kill();
            let _ = child.wait();
            // A case that goes on wants no key left down (a failed one goes
            // no further, and its server goes with it).
            if let Some(release) = self.release.as_mut()
                && !thread::panicking()
            {
                run_tool(release, TOOL_TIMEOUT);
            }
        }
    }
}

/// How to launch a window.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    /// `GTK_A11Y=test` for the `a11y` walk (else `none`).
    pub a11y: bool,
    /// Extra variables (`QREC_GUI_TEST=1,stuck-gst`, fake hooks…).
    pub env: Vec<(String, String)>,
    /// A `PATH` of its own (a missing ffmpeg).
    pub path: Option<OsString>,
    /// Another `qrec` than the one Cargo built: the package's
    /// (`result/bin/qrec`, G§6.4; WP10).
    pub bin: Option<PathBuf>,
    /// Variables the window doesn't get, from the env or the harness (the
    /// dev shell's plugin, schema and font paths, which the package's
    /// wrapper sets itself); never [`DISPLAY_VARS`].
    pub unset: Vec<String>,
    /// The window runs under `strace -f`, its opens written here (G§8.6's
    /// GPU probe, [`Launch::traced`]).
    pub strace: Option<PathBuf>,
    /// No `GDK_BACKEND`: the window picks its display from the session's
    /// variables alone, as a desktop's launch does
    /// ([`Launch::session_backend`]).
    pub session_backend: bool,
    /// Run as `qrec <args> -v` in this folder instead of `--project`: the
    /// launch that decides what to open (SPEC §4.4, [`Launch::bare_in`]).
    pub bare: Option<(PathBuf, Vec<String>)>,
}

impl Launch {
    pub fn a11y() -> Self {
        Self {
            a11y: true,
            ..Self::default()
        }
    }

    pub fn with_env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_owned(), value.to_owned()));
        self
    }

    /// `qrec <args> -v` in `cwd`, no `--project` (`args` may be empty).
    pub fn bare_in(cwd: &Path, args: &[&str]) -> Self {
        Self {
            bare: Some((
                cwd.to_path_buf(),
                args.iter().map(|a| (*a).to_owned()).collect(),
            )),
            ..Self::default()
        }
    }

    /// Under `strace -f -e trace=open,openat,openat2`, into `trace`.
    pub fn traced(mut self, trace: &Path) -> Self {
        self.strace = Some(trace.to_path_buf());
        self
    }

    /// Without `GDK_BACKEND`: the window picks the display itself
    /// (`app::display_target`: on X11 from `DISPLAY` alone, the nested
    /// sway's `WAYLAND_DISPLAY` on sway).
    pub fn session_backend(mut self) -> Self {
        self.session_backend = true;
        self
    }
}

/// A launched window.
pub struct Gui {
    group: Group,
    /// The window's own pid (its group's, but under strace: strace's child).
    pid: u32,
    runtime: PathBuf,
    /// Its stdout and stderr.
    pub log: PathBuf,
    state_home: PathBuf,
}

/// The first child of process `pid` (`/proc/<pid>/task/<pid>/children`).
fn first_child(pid: u32) -> Option<u32> {
    fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

impl Gui {
    /// The window's process id.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// One request on its window's test control channel (G§3.18,
    /// `qrec-gui-test-<pid>.sock`) and its reply.
    pub fn ctl(&self, request: Value) -> Value {
        self.try_ctl(&request)
            .unwrap_or_else(|| panic!("no reply to {request}: the channel closed"))
    }

    /// An action that ends the window (`blocking.quit`, `app.quit`): `ok`,
    /// or no reply at all when the window is gone before its channel's
    /// thread wrote it (the main loop hands the reply over, then the quit
    /// may end the process first: seen on a machine loaded by a parallel
    /// run). The case then checks the exit.
    pub fn quit_action(&self, id: &str) {
        if let Some(reply) = self.try_ctl(&json!({"op": "action", "id": id})) {
            assert_eq!(reply["ok"], true, "{id}: {reply}");
        }
    }

    /// The `keyboard` op's reply within `wait_ms`, or `None` when the
    /// window doesn't answer (gone, not listening yet, or stalled past it).
    fn keyboard_state(&self, wait_ms: u64) -> Option<KeyboardState> {
        keyboard_state(&test_socket(&self.runtime, self.pid()), wait_ms)
    }

    /// [`Gui::ctl`], `None` when the channel closes without a reply.
    fn try_ctl(&self, request: &Value) -> Option<Value> {
        let socket = test_socket(&self.runtime, self.pid());
        let wait = request["timeoutMs"].as_u64().unwrap_or(10_000);
        let deadline = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(e) => {
                    assert!(
                        Instant::now() < deadline,
                        "no test channel at {} ({e}); log {}",
                        socket.display(),
                        self.log.display()
                    );
                    thread::sleep(Duration::from_millis(50));
                }
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_millis(wait + 5_000)))
            .expect("a timeout");
        let mut writer = stream.try_clone().expect("clone the stream");
        writeln!(writer, "{request}").expect("send the request");
        let mut line = String::new();
        let read = BufReader::new(&stream)
            .read_line(&mut line)
            .unwrap_or_else(|e| panic!("no reply to {request}: {e}"));
        if read == 0 {
            return None;
        }
        Some(serde_json::from_str(line.trim()).unwrap_or_else(|e| panic!("{line:?}: {e}")))
    }

    /// `waitIdle` (G§3.18): panics when the window doesn't settle in 30 s.
    pub fn wait_idle(&self) -> u64 {
        self.wait_idle_within(Duration::from_secs(30))
    }

    /// [`Gui::wait_idle`] within `within` (a window that compiles its GL
    /// programs in software, gui_text's, at 2× under a parallel run).
    pub fn wait_idle_within(&self, within: Duration) -> u64 {
        let ms = u64::try_from(within.as_millis()).unwrap_or(u64::MAX);
        let reply = self.ctl(json!({"op": "waitIdle", "timeoutMs": ms}));
        assert_eq!(reply["ok"], true, "waitIdle: {reply}");
        reply["rev"].as_u64().unwrap_or(0)
    }

    /// `regions`, with the widgets named in `names` too.
    pub fn regions(&self, names: &[&str]) -> BTreeMap<String, [f64; 4]> {
        let reply = self.ctl(json!({"op": "regions", "names": names}));
        serde_json::from_value(reply["regions"].clone()).unwrap_or_else(|e| panic!("{reply}: {e}"))
    }

    /// The text of the labels under widget `name`.
    pub fn labels(&self, name: &str) -> Vec<String> {
        let reply = self.ctl(json!({"op": "labels", "name": name}));
        serde_json::from_value(reply["labels"].clone()).unwrap_or_default()
    }

    /// The values of the text fields under widget `name`, by their nearest
    /// given name (`"inspector-x": "1280"`).
    pub fn entries(&self, name: &str) -> BTreeMap<String, String> {
        let reply = self.ctl(json!({"op": "labels", "name": name}));
        serde_json::from_value(reply["entries"].clone()).unwrap_or_default()
    }

    /// The `local` summary.
    pub fn local(&self) -> Value {
        self.ctl(json!({"op": "local"}))
    }

    /// Waits until `local`'s startup phase is `phase` (`open`, `blocked`).
    pub fn wait_phase(&self, phase: &str, within: Duration) -> Value {
        let deadline = Instant::now() + within;
        loop {
            let local = self.local();
            assert_eq!(
                local["pid"].as_u64(),
                Some(u64::from(self.pid())),
                "another window answered: {local}"
            );
            if local["startup"]["phase"] == phase {
                return local;
            }
            assert!(
                Instant::now() < deadline,
                "the window never got to {phase}: {local}; log {}",
                self.log.display()
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sends `signal` (`TERM`, `INT`) to the window's process.
    pub fn signal(&self, signal: &str) {
        let sig = Signal::from_name(signal).unwrap_or_else(|| panic!("no signal {signal}"));
        assert!(process::signal(self.pid(), sig), "kill -{signal} failed");
    }

    /// Its exit code once it exits within `within` (`None`: still running).
    pub fn wait_exit(&mut self, within: Duration) -> Option<i32> {
        let deadline = Instant::now() + within;
        loop {
            if let Ok(Some(status)) = self.group.child.try_wait() {
                return status.code();
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether it still runs.
    pub fn running(&mut self) -> bool {
        matches!(self.group.child.try_wait(), Ok(None))
    }

    /// The window's own log (`$XDG_STATE_HOME/qrec/gui-*.log`): every one of
    /// the env, concatenated.
    pub fn gui_log(&self) -> String {
        let dir = self.state_home.join("qrec");
        let mut text = String::new();
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("gui-") && name.ends_with(".log") {
                text.push_str(&fs::read_to_string(entry.path()).unwrap_or_default());
            }
        }
        text
    }

    /// Its stdout and stderr so far.
    pub fn output(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Fails on any GLib or GTK critical the window printed (`…-CRITICAL
    /// **`): the WP7 integration audit found a GES fade's out-of-range
    /// `volume` on every Program load and a tooltip allocated under its
    /// minimum after each drag, both in the logs, failing nothing.
    pub fn assert_no_criticals(&self) {
        let output = self.output();
        let criticals: Vec<&str> = output
            .lines()
            .filter(|l| l.contains("-CRITICAL **"))
            .collect();
        assert!(criticals.is_empty(), "criticals: {criticals:#?}");
    }
}

/// GSettings schema folders from `XDG_DATA_DIRS` (Nix keeps them under
/// `share/gsettings-schemas/<pkg>/glib-2.0/schemas`; libadwaita's fallback
/// without a settings portal needs `org.gnome.desktop.interface`).
fn schema_dirs() -> String {
    let mut dirs = Vec::new();
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    for base in data.split(':').filter(|d| !d.is_empty()) {
        let base = Path::new(base);
        let mut candidates = vec![base.join("glib-2.0/schemas")];
        for entry in fs::read_dir(base.join("gsettings-schemas"))
            .into_iter()
            .flatten()
            .flatten()
        {
            candidates.push(entry.path().join("glib-2.0/schemas"));
        }
        for dir in candidates {
            if dir.join("gschemas.compiled").is_file() {
                let text = dir.display().to_string();
                if !dirs.contains(&text) {
                    dirs.push(text);
                }
            }
        }
    }
    dirs.join(":")
}

/// BRIEF §2.1 at 1600×1000 (G§8.4's base set; the ruler's corner cell is in
/// the ruler, so the headers and the time area start at y 720).
pub const BRIEF_REGIONS: [(&str, [f64; 4]); 14] = [
    ("region-header", [0.0, 0.0, 1600.0, 48.0]),
    ("region-stage", [0.0, 48.0, 1216.0, 608.0]),
    ("preview", [128.0, 64.0, 960.0, 540.0]),
    ("transport", [128.0, 612.0, 960.0, 36.0]),
    ("region-panel", [1216.0, 48.0, 384.0, 920.0]),
    ("region-timeline", [0.0, 656.0, 1216.0, 312.0]),
    ("timeline-toolbar", [0.0, 656.0, 1216.0, 36.0]),
    ("ruler", [0.0, 692.0, 1216.0, 28.0]),
    ("track-headers", [0.0, 720.0, 176.0, 248.0]),
    ("time-area", [176.0, 720.0, 1040.0, 248.0]),
    ("video-row", [176.0, 720.0, 1040.0, 76.0]),
    ("lane-A1", [176.0, 800.0, 1040.0, 56.0]),
    ("lane-A2", [176.0, 860.0, 1040.0, 56.0]),
    ("region-hintbar", [0.0, 968.0, 1600.0, 32.0]),
];

/// The regions every window has from WP0b on (the named parts come with
/// their owners: WP3, WP4).
pub const WP0B_REGIONS: [&str; 5] = [
    "region-header",
    "region-stage",
    "region-panel",
    "region-timeline",
    "region-hintbar",
];

/// The regions every window on the design fixture has since round 3
/// (WP3, WP4 and WP6 merged; the panel is WP5's since its merge): all of
/// BRIEF §2.1's, the stage's preview and transport (WP4) and the timeline's
/// parts (WP3) with them.
pub const MERGED_REGIONS: [&str; 14] = [
    "region-header",
    "region-stage",
    "preview",
    "transport",
    "region-panel",
    "region-timeline",
    "timeline-toolbar",
    "ruler",
    "track-headers",
    "time-area",
    "video-row",
    "lane-A1",
    "lane-A2",
    "region-hintbar",
];

/// Checks `actual` against `expected` (±1 px × `scale`): every name in
/// `required` must be there; the others are checked when present.
pub fn assert_regions(
    actual: &BTreeMap<String, [f64; 4]>,
    expected: &[(&str, [f64; 4])],
    required: &[&str],
    scale: f64,
) {
    let mut wrong = Vec::new();
    for (name, want) in expected {
        match actual.get(*name) {
            Some(got) => {
                let off = got
                    .iter()
                    .zip(want)
                    .any(|(g, w)| (g - w).abs() > 1.0 * scale.max(1.0));
                if off {
                    wrong.push(format!("{name}: {got:?}, want {want:?}"));
                }
            }
            None if required.contains(name) => wrong.push(format!("{name}: missing")),
            None => {}
        }
    }
    assert!(
        wrong.is_empty(),
        "regions off (±1 px): {wrong:#?}\nall: {actual:#?}"
    );
}

/// The mean grey level (0–255) of `rect` (x, y, w, h in the PNG's px) of
/// a screenshot: ffmpeg's 16×9 grey thumbnail of it.
pub fn mean_grey(png: &Path, [x, y, w, h]: [u32; 4]) -> f64 {
    let out = run_tool(
        Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(png)
            .args([
                "-vf",
                &format!("crop={w}:{h}:{x}:{y},scale=16:9,format=gray"),
                "-f",
                "rawvideo",
                "-",
            ]),
        TOOL_TIMEOUT,
    );
    assert_eq!(
        out.stdout.len(),
        16 * 9,
        "a 16×9 thumbnail of {}: {}",
        png.display(),
        out.stderr
    );
    out.stdout.iter().map(|&b| f64::from(b)).sum::<f64>() / (16.0 * 9.0)
}

/// The pixels (RGB) of `rect` (x, y, w, h in the PNG's px) of a screenshot,
/// row by row.
pub fn rgb_pixels(png: &Path, [x, y, w, h]: [u32; 4]) -> Vec<[u8; 3]> {
    let out = run_tool(
        Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(png)
            .args([
                "-vf",
                &format!("crop={w}:{h}:{x}:{y},format=rgb24"),
                "-f",
                "rawvideo",
                "-",
            ]),
        TOOL_TIMEOUT,
    );
    assert_eq!(
        out.stdout.len(),
        (w * h * 3) as usize,
        "{w}×{h} pixels of {}: {}",
        png.display(),
        out.stderr
    );
    out.stdout.as_chunks::<3>().0.to_vec()
}

/// How many pixels of `rect` are within `tolerance` of `color` on every
/// channel.
pub fn count_near(png: &Path, rect: [u32; 4], color: [u8; 3], tolerance: u8) -> usize {
    rgb_pixels(png, rect)
        .iter()
        .filter(|p| p.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= tolerance))
        .count()
}

/// A color token of a theme (`design/tokens/qrec-tokens.json`), as RGB (its
/// alpha left out).
pub fn token_rgb(theme: &str, name: &str) -> [u8; 3] {
    let path = repo().join("design/tokens/qrec-tokens.json");
    let tokens: Value =
        serde_json::from_str(&fs::read_to_string(path).expect("the tokens")).expect("tokens JSON");
    let hex = tokens["colors"][name][theme]
        .as_str()
        .unwrap_or_else(|| panic!("no color {name} in {theme}"));
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).expect("a hex color");
    [byte(1), byte(3), byte(5)]
}

/// The key caps' fills (Swamp Night's `keycap`) in `rect` (logical px) of a
/// screenshot, left to right, as logical `[x, y, w, h]`: each run of
/// columns with 4 or more `keycap` pixels, and the rows of the run with 4
/// or more (a cap's size and place inside its 1 px stroke and 2 px bottom
/// edge; WP10's shot review). A legend can split a small cap's fill. At a
/// fractional scale an edge of a fill blends with the stroke: a device px
/// less.
pub fn keycap_fills(opts: &Options, png: &Path, rect: [f64; 4]) -> Vec<[f64; 4]> {
    let [x, y, w, h] = opts.rect_px(rect);
    let pixels = rgb_pixels(png, [x, y, w, h]);
    let keycap = token_rgb("swamp-night", "keycap");
    let at = |c: u32, r: u32| pixels[(r * w + c) as usize] == keycap;
    let filled = |c: u32| (0..h).filter(|&r| at(c, r)).count() >= 4;
    let logical = |v: u32| f64::from(v) / opts.scale;
    let mut fills = Vec::new();
    let mut c = 0;
    while c < w {
        if !filled(c) {
            c += 1;
            continue;
        }
        let first = c;
        while c < w && filled(c) {
            c += 1;
        }
        let rows: Vec<u32> = (0..h)
            .filter(|&r| (first..c).filter(|&k| at(k, r)).count() >= 4)
            .collect();
        if let (Some(&top), Some(&bottom)) = (rows.first(), rows.last()) {
            fills.push([
                logical(x + first),
                logical(y + top),
                logical(c - first),
                logical(bottom + 1 - top),
            ]);
        }
    }
    fills
}

/// A PNG's size in px (its `IHDR`).
pub fn png_size(png: &Path) -> (u32, u32) {
    let mut head = [0u8; 24];
    fs::File::open(png)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .unwrap_or_else(|e| panic!("{}: {e}", png.display()));
    assert!(
        head.starts_with(b"\x89PNG") && &head[12..16] == b"IHDR",
        "{} isn't a PNG",
        png.display()
    );
    let be = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    (be(16), be(20))
}

/// The live picture at BRIEF's 1:2 preview (128, 64, 960, 540) of a
/// 1600×1000 shot isn't black: the fake sources' bars show (a pipeline the
/// engine just rebuilt draws black until its sources deliver, G§3.18). At
/// any output scale: the shot's width says it (1600 logical px).
pub fn assert_live_picture_drawn(png: &Path) {
    let scale = f64::from(png_size(png).0) / 1600.0;
    assert_live_picture_drawn_at(png, [128.0, 64.0, 960.0, 540.0].map(|v| v * scale));
}

/// The live picture at `rect` (a preview's window rect in the shot's device
/// px: `Options::device`) isn't black: the adaptive layouts' preview
/// (G§3.15).
pub fn assert_live_picture_drawn_at(png: &Path, [x, y, w, h]: [f64; 4]) {
    let px = |v: f64| v.round().max(0.0) as u32;
    let grey = mean_grey(png, [px(x), px(y), px(w), px(h)]);
    assert!(
        grey > 40.0,
        "the live picture at {:?} is black (mean grey {grey:.1}): {}",
        [x, y, w, h],
        png.display()
    );
}

/// The heights the window's preview cache scaled its strip images and
/// frames to (`scale=-2:<h>` of each ffmpeg run in the project's
/// `.qrec/logs/preview.log`): 72 px × the window's scale factor (G§3.11).
pub fn preview_heights(project: &Path) -> BTreeSet<u32> {
    let log = fs::read_to_string(project.join(".qrec/logs/preview.log")).unwrap_or_default();
    log.lines()
        .filter(|l| l.contains("] $ ffmpeg "))
        .filter_map(|l| {
            let rest = &l[l.find("scale=-2:")? + "scale=-2:".len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

/// The window's whole scale factor on an output of `scale` (GTK rounds a
/// fractional scale up and the compositor scales the buffer down).
pub fn scale_factor(scale: f64) -> u32 {
    scale.ceil().max(1.0) as u32
}

/// Polls `check` every 50 ms until it gives `Some` (within `within`): what
/// a held key run (`Nested::keys_held`) waits on before a shot.
pub fn poll<T>(within: Duration, what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Waits for a background child ([`Nested::cli_background`]) to exit
/// within `within`; past that it is killed and the case fails (every wait
/// has a deadline, G§8.4).
pub fn reap_within(mut child: Child, within: Duration, what: &str) -> std::process::ExitStatus {
    let deadline = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{what} didn't exit within {within:?} ({other:?})");
            }
        }
    }
}

/// Waits until `qrec status --json` says the project's host is a GUI.
pub fn wait_for_gui_host(nested: &Nested, project: &Path, within: Duration) -> Value {
    let deadline = Instant::now() + within;
    loop {
        let status = nested.cli_json(project, &["status"]);
        if status["data"]["host"] == "gui" {
            return status;
        }
        assert!(Instant::now() < deadline, "no GUI host answered: {status}");
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default output is BRIEF's 1600×1000 logical px at any scale (at
    /// 2 it was a 1600×1000 mode: 800×500 logical, under the window's
    /// 800×600 minimum, Narrow and compact).
    #[test]
    fn the_default_output_is_1600_by_1000_logical_at_any_scale() {
        for scale in [1.0, 1.5, 2.0] {
            let opts = Options::at_scale(1600, 1000, scale);
            assert_eq!(opts.logical(), (1600.0, 1000.0), "at {scale}");
        }
        let two = Options::at_scale(1600, 1000, 2.0);
        assert_eq!((two.width, two.height), (3200, 2000));
        let default = Options::default();
        assert_eq!(default.logical(), (1600.0, 1000.0));
        assert_eq!(Options::size(1300, 1000).logical(), (1300.0, 1000.0));
    }

    /// A suite-wide scale run writes its shots apart (WP10): the scale-1
    /// shots of the same names stay.
    #[test]
    fn scale_runs_shoot_into_their_own_folder() {
        let repo = Path::new("/r");
        assert_eq!(
            shots_dir_at(repo, "wp4", None),
            Path::new("/r/tmp/gui-shots/wp4")
        );
        assert_eq!(
            shots_dir_at(repo, "wp4", Some(2.0)),
            Path::new("/r/tmp/gui-shots/scale/2/wp4")
        );
        assert_eq!(
            shots_dir_at(repo, "wp7", Some(1.5)),
            Path::new("/r/tmp/gui-shots/scale/1.5/wp7")
        );
    }

    /// A case's probes take logical px to a shot's device px: rects scale,
    /// and a pixel probe reads the device pixel under the logical pixel's
    /// center (at 1.5 a 1 px rule at y 47 covers device rows 70.5–72: row
    /// 71 is all rule, row 70 half the ground above it).
    #[test]
    fn probes_take_logical_px_to_device_px() {
        let one = Options::at_scale(1600, 1000, 1.0);
        let half = Options::at_scale(1600, 1000, 1.5);
        let two = Options::at_scale(1600, 1000, 2.0);
        let preview = [128.0, 64.0, 960.0, 540.0];
        assert_eq!(one.rect_px(preview), [128, 64, 960, 540]);
        assert_eq!(half.rect_px(preview), [192, 96, 1440, 810]);
        assert_eq!(two.rect_px(preview), [256, 128, 1920, 1080]);
        assert_eq!(half.device([1.0, 2.0, 3.0, 4.0]), [1.5, 3.0, 4.5, 6.0]);
        assert_eq!(one.pixel_px(1000.0, 47.0), (1000, 47));
        assert_eq!(half.pixel_px(1000.0, 47.0), (1500, 71));
        assert_eq!(two.pixel_px(1000.0, 47.0), (2001, 95));
        assert_eq!(half.px(46.4), 70);
    }

    /// `png_size` reads a PNG's header: the frames are 1600×1000.
    #[test]
    fn png_size_reads_the_header() {
        let frame = repo().join("design/screens/S02-live-idle.png");
        if frame.exists() {
            assert_eq!(png_size(&frame), (1600, 1000));
        }
    }

    /// `QREC_TEST_DISPLAY` picks the session: X11 for `x11`, else sway; a
    /// value it doesn't know fails the case rather than run it on sway. A
    /// case's `Options::x11` wins.
    #[test]
    fn qrec_test_display_picks_the_session() {
        assert_eq!(session_kind(None), SessionKind::Sway);
        for value in ["", "sway", "wayland"] {
            assert_eq!(session_kind(Some(value)), SessionKind::Sway, "{value}");
        }
        assert_eq!(session_kind(Some("x11")), SessionKind::X11);
        for unknown in ["X11", "xorg", "1"] {
            let caught = std::panic::catch_unwind(|| session_kind(Some(unknown)));
            assert!(caught.is_err(), "{unknown} is refused");
        }
        let x11 = Options::size(1366, 768).x11();
        assert_eq!(
            (x11.session, x11.logical()),
            (SessionKind::X11, (1366.0, 768.0))
        );
    }

    /// `QREC_TEST_MESA` picks the Mesa every GL path loads: the folder it
    /// names, else NixOS's system drivers (unset or empty); a folder that
    /// isn't there fails the case. EGL's vendor file and GBM's backends are
    /// that Mesa's.
    #[test]
    fn qrec_test_mesa_picks_the_mesa() {
        let system = Path::new("/run/opengl-driver");
        assert_eq!(mesa_at(None), system);
        assert_eq!(mesa_at(Some(OsStr::new(""))), system);
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(mesa_at(Some(here.as_os_str())), here);
        let caught = std::panic::catch_unwind(|| mesa_at(Some(OsStr::new("/nonexistent/mesa"))));
        assert!(caught.is_err(), "a Mesa that isn't there fails the case");
        assert_eq!(
            mesa_env_at(Path::new("/m")),
            [
                (
                    "__EGL_VENDOR_LIBRARY_FILENAMES",
                    OsString::from("/m/share/glvnd/egl_vendor.d/50_mesa.json")
                ),
                ("GBM_BACKENDS_PATH", OsString::from("/m/lib/gbm")),
            ]
        );
    }

    /// The dev shell's Mesa holds what the variables name: a vendor file
    /// whose library is its own `libEGL_mesa.so.0`, and its GBM backend,
    /// with no NVIDIA one beside it. Outside the dev shell (no
    /// `QREC_TEST_MESA`) there is nothing to check.
    #[test]
    fn the_dev_shells_mesa_has_its_egl_and_no_nvidia_gbm() {
        let Some(root) = std::env::var_os(TEST_MESA).filter(|v| !v.is_empty()) else {
            eprintln!("skipped: no {TEST_MESA} (outside the dev shell)");
            return;
        };
        let root = mesa_at(Some(root.as_os_str()));
        let [(_, vendor), (_, gbm)] = mesa_env_at(&root);
        let (vendor, gbm) = (PathBuf::from(vendor), PathBuf::from(gbm));
        let json: Value = serde_json::from_str(
            &fs::read_to_string(&vendor).unwrap_or_else(|e| panic!("{}: {e}", vendor.display())),
        )
        .unwrap_or_else(|e| panic!("{}: {e}", vendor.display()));
        let library = Path::new(json["ICD"]["library_path"].as_str().unwrap_or_default());
        assert!(
            library.ends_with("libEGL_mesa.so.0") && library.starts_with(&root),
            "{} loads {}",
            vendor.display(),
            library.display()
        );
        let backends: Vec<String> = fs::read_dir(&gbm)
            .unwrap_or_else(|e| panic!("{}: {e}", gbm.display()))
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            backends.iter().any(|b| b == "dri_gbm.so")
                && !backends.iter().any(|b| b.contains("nvidia")),
            "{}: {backends:?}",
            gbm.display()
        );
    }

    /// A CLI's extra variables may set the fake hooks or a `PATH`, never a
    /// display (WP8).
    #[test]
    fn a_clis_variables_name_no_display() {
        assert_no_display_vars(&[
            ("PATH", OsString::from("/bin")),
            ("QREC_FAKE_EOS_DELAY_MS", OsString::from("6000")),
        ]);
        let caught = std::panic::catch_unwind(|| {
            assert_no_display_vars(&[("WAYLAND_DISPLAY", OsString::from("wayland-1"))]);
        });
        assert!(caught.is_err(), "WAYLAND_DISPLAY is refused");
    }

    /// A background child that exits is reaped with its status.
    #[test]
    fn reap_within_returns_the_exit_status() {
        let child = Command::new("sh")
            .args(["-c", "exit 3"])
            .spawn()
            .expect("run sh");
        let status = reap_within(child, Duration::from_secs(10), "sh");
        assert_eq!(status.code(), Some(3));
    }

    /// One that outlives its deadline is killed and the case fails (a
    /// `Child::wait` would have waited forever).
    #[test]
    fn reap_within_kills_a_child_past_its_deadline() {
        let child = Command::new("sleep").arg("30").spawn().expect("run sleep");
        let pid = child.id();
        let started = Instant::now();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            reap_within(child, Duration::from_millis(200), "sleep 30")
        }));
        let message = caught.expect_err("a panic past the deadline");
        let text = message
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(text.contains("sleep 30 didn't exit within"), "{text}");
        assert!(started.elapsed() < Duration::from_secs(10));
        // Killed and reaped: no such process any more.
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists(),
            "pid {pid} lives"
        );
    }
}
