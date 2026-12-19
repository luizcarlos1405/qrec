//! GStreamer's plugin scan without the GPU probers (A§8.10).
//!
//! GStreamer runs every plugin's `plugin_init` while it builds its
//! registry, and six plugins start GPU drivers or open render nodes there
//! ([`DENIED`]): nvcodec (CUDA), qsv and msdk (Intel's media SDKs), hip
//! (AMD's, or CUDA), vaapi (gstreamer-vaapi, which picks a render node of
//! its own) and vulkan (every driver the Vulkan loader lists). On a machine
//! with an NVIDIA GPU any of them can stall `gst::init`, and the variables
//! and device nodes their registry entries depend on make GStreamer rescan
//! them. Qrec uses none of them.
//!
//! So [`crate::gpu::prepare_gpu_env`] calls [`prepare`] before any thread.
//! Each folder GStreamer would scan ([`plan`], in GStreamer's order:
//! `GST_PLUGIN_PATH_1_0`, else `GST_PLUGIN_PATH`; then
//! `GST_PLUGIN_SYSTEM_PATH_1_0`, else `GST_PLUGIN_SYSTEM_PATH`, else
//! GStreamer's default, the user's plugin folder and the one next to
//! libgstreamer) that holds one of them is replaced, at its place in the
//! list, by a copy without them: a folder of symlinks,
//! `<cache>/qrec/gst-plugins-<key>` ([`mirror_dir`]), else the same under
//! `$XDG_RUNTIME_DIR/qrec`, brought in line with the folder at every start
//! ([`sync`], which first makes sure that no one else can write there).
//! When neither can be built the folder stays, and the note says that
//! GStreamer will scan the probers ([`resolve`]). The variable
//! is set only when a folder was replaced. The processes a Qrec process
//! starts inherit it, and every start finds a folder's copy at the same
//! path, so GStreamer's registry, which rescans a plugin whose file name
//! changed, rescans the copied plugins only at the first start with a copy.
//!
//! Copies are never deleted: each is a few KB of links, a new one appears
//! only when a folder's path or inode changes, and one that looks unused
//! from here may be in use by a Qrec in another mount namespace that
//! shares `$HOME` (a distrobox). The inode keeps a distrobox's copy apart
//! from the host's and stays the same across container starts, where an
//! overlay's device number doesn't ([`mirror_dir`]).

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use qrec_core::hash::sha256_hex;

use crate::gpu::{EnvChange, GpuEnvPlan, qrec_cache_dir};
use crate::paths;

/// The plugins a Qrec process never lets GStreamer scan, by file name:
/// each starts GPU drivers, or opens render nodes, in its `plugin_init`.
/// The packages leave the same names out when they are built, so their
/// folders need no copy: flake.nix's `gstPluginsBadFiltered` and the
/// AppImage's `DROP_GST_PLUGINS` (packaging/appimage/build.sh, which also
/// drops gst-python); a test keeps the three lists in step.
pub const DENIED: [&str; 6] = [
    "libgsthip.so",
    "libgstmsdk.so",
    "libgstnvcodec.so",
    "libgstqsv.so",
    "libgstvaapi.so",
    "libgstvulkan.so",
];

/// GStreamer's plugin path, scanned first.
pub const PLUGIN_PATH: &str = "GST_PLUGIN_PATH_1_0";
/// GStreamer's system plugin path, scanned next.
pub const PLUGIN_SYSTEM_PATH: &str = "GST_PLUGIN_SYSTEM_PATH_1_0";

/// Each variable GStreamer reads and the one it falls back to when that
/// one is unset (set but empty counts as set), in scan order.
const VARS: [(&str, &str); 2] = [
    (PLUGIN_PATH, "GST_PLUGIN_PATH"),
    (PLUGIN_SYSTEM_PATH, "GST_PLUGIN_SYSTEM_PATH"),
];

/// A copy's name: this and 16 hex digits ([`mirror_dir`]).
const COPY_PREFIX: &str = "gst-plugins-";

/// The temporary links [`sync`] renames over a wrong entry:
/// `<root>/.gst-plugins-link-<pid>-<n>`, next to the copies, never in one,
/// and not ending in `.so`, so no scan ever sees one.
const TEMP_PREFIX: &str = ".gst-plugins-link-";

/// What [`plan`] reads, so that it stays pure.
pub struct FilterInputs<'a> {
    /// An inherited environment variable (`None` when unset).
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// libgstreamer's folder ([`libgstreamer_dir`]), whose `gstreamer-1.0`
    /// is GStreamer's default system folder. Needed only when neither
    /// system path variable is set.
    pub libgstreamer_dir: Option<&'a Path>,
    /// A folder's inode and entries; `None` when it can't be listed.
    pub list: &'a dyn Fn(&Path) -> Option<Folder>,
}

/// A folder [`FilterInputs::list`] could list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    /// Its inode number (`st_ino`), part of its copy's name.
    pub ino: u64,
    /// The names of its entries.
    pub names: BTreeSet<OsString>,
}

/// A folder that a copy without its GPU probers replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mirror {
    /// The folder, as listed.
    pub source: PathBuf,
    /// Where its copy may go, in order: under `<cache>/qrec`, then under
    /// `$XDG_RUNTIME_DIR/qrec` ([`mirror_dir`]; each only when its
    /// variable is an absolute path).
    pub dirs: Vec<CopyDir>,
    /// The entries the copy links to: all of them but [`DENIED`]'s.
    pub keep: BTreeSet<OsString>,
    /// The [`DENIED`] names the folder holds, in [`DENIED`]'s order.
    pub left_out: Vec<&'static str>,
}

/// A place for a [`Mirror`]'s copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyDir {
    /// `<root>/gst-plugins-<key>` ([`mirror_dir`]).
    pub path: PathBuf,
    /// Its root is `$XDG_RUNTIME_DIR/qrec`, Qrec's runtime folder, which
    /// [`sync`] checks as A§8.2 does (exactly 0700); else it is
    /// `<cache>/qrec`.
    pub runtime: bool,
}

/// A folder copies go in ([`copy_roots`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Root {
    dir: PathBuf,
    /// `$XDG_RUNTIME_DIR/qrec` ([`CopyDir::runtime`]).
    runtime: bool,
}

/// One entry of a plugin path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// Kept byte for byte: empty, relative, missing, unreadable, or
    /// without a prober.
    Keep(String),
    /// Replaced by its copy.
    Mirror(Mirror),
}

/// A plugin path variable with at least one folder to replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathVar {
    /// [`PLUGIN_PATH`] or [`PLUGIN_SYSTEM_PATH`].
    pub key: &'static str,
    /// Its inherited value; `None` when the list came from the unsuffixed
    /// variable or from GStreamer's default.
    pub previous: Option<String>,
    pub entries: Vec<Entry>,
}

/// What [`plan`] decided.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginPlan {
    /// Only the variables with a [`Entry::Mirror`].
    pub vars: Vec<PathVar>,
    pub notes: Vec<String>,
}

/// What one [`sync`] did to a copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncStats {
    /// Links made where nothing was.
    pub created: usize,
    /// Wrong entries (another target, or not a link) replaced.
    pub replaced: usize,
    /// Entries that aren't a kept name, removed.
    pub removed: usize,
}

/// Decides which folders to replace (pure: it reads only through
/// `inputs`). Each variable in GStreamer's scan order: the list GStreamer
/// would scan, split on `:`; an absolute path to a folder that `list` can
/// list and that holds a [`DENIED`] name becomes a [`Mirror`], any other
/// entry stays byte for byte. A copy a Qrec process already made (an
/// inherited list) holds no prober, so it stays, noted.
pub fn plan(inputs: &FilterInputs<'_>) -> PluginPlan {
    let mut out = PluginPlan::default();
    let roots = copy_roots(inputs.env);
    for (key, fallback) in VARS {
        let (value, previous) = match ((inputs.env)(key), (inputs.env)(fallback)) {
            (Some(value), _) => (value.clone(), Some(value)),
            (None, Some(value)) => (value, None),
            (None, None) if key == PLUGIN_SYSTEM_PATH => match default_system_path(inputs) {
                Ok(value) => (value, None),
                Err(note) => {
                    out.notes.push(note);
                    continue;
                }
            },
            (None, None) => continue,
        };
        let entries: Vec<Entry> = value
            .split(':')
            .map(|text| plan_entry(text, inputs, &roots, &mut out.notes))
            .collect();
        if entries.iter().any(|e| matches!(e, Entry::Mirror(_))) {
            out.vars.push(PathVar {
                key,
                previous,
                entries,
            });
        }
    }
    out
}

/// [`plan`]'s rule for one entry of a list.
fn plan_entry(
    text: &str,
    inputs: &FilterInputs<'_>,
    roots: &[Root],
    notes: &mut Vec<String>,
) -> Entry {
    let path = Path::new(text);
    let folder = path.is_absolute().then(|| (inputs.list)(path)).flatten();
    let Some(folder) = folder else {
        return Entry::Keep(text.to_owned());
    };
    let left_out: Vec<&'static str> = DENIED
        .into_iter()
        .filter(|name| folder.names.contains(OsStr::new(name)))
        .collect();
    if left_out.is_empty() {
        if is_copy(path, roots) {
            notes.push(format!(
                "GStreamer scans {text}, a copy without the GPU probers made by the Qrec \
                 process that started this one"
            ));
        }
        return Entry::Keep(text.to_owned());
    }
    if roots.is_empty() {
        notes.push(format!(
            "no folder for a copy of {text} without the GPU probers (XDG_CACHE_HOME, HOME and \
             XDG_RUNTIME_DIR are unset or relative): GStreamer will scan {}, GPU probers that \
             can stall its plugin scan",
            names(&left_out)
        ));
        return Entry::Keep(text.to_owned());
    }
    let keep = folder
        .names
        .iter()
        .filter(|name| {
            !DENIED
                .iter()
                .any(|denied| OsStr::new(denied) == name.as_os_str())
        })
        .cloned()
        .collect();
    Entry::Mirror(Mirror {
        source: path.to_path_buf(),
        dirs: roots
            .iter()
            .map(|root| CopyDir {
                path: mirror_dir(&root.dir, path, folder.ino),
                runtime: root.runtime,
            })
            .collect(),
        keep,
        left_out,
    })
}

/// Where copies go, in order: `<cache>/qrec` (the registry's folder,
/// [`qrec_cache_dir`]), then `$XDG_RUNTIME_DIR/qrec`, each only when it is
/// an absolute path: a copy must name the same folder from any working
/// directory. One folder that is both is checked as the runtime one.
fn copy_roots(env: &dyn Fn(&str) -> Option<String>) -> Vec<Root> {
    let cache = qrec_cache_dir(env).map(|dir| Root {
        dir: PathBuf::from(dir),
        runtime: false,
    });
    let runtime = env("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| Root {
            dir: Path::new(&dir).join("qrec"),
            runtime: true,
        });
    let mut roots: Vec<Root> = [cache, runtime]
        .into_iter()
        .flatten()
        .filter(|root| root.dir.is_absolute())
        .collect();
    roots.dedup_by(|later, kept| {
        let same = later.dir == kept.dir;
        if same {
            kept.runtime |= later.runtime;
        }
        same
    });
    roots
}

/// GStreamer's system path when neither variable is set: the user's plugin
/// folder (in GLib's user data folder: `XDG_DATA_HOME`, else
/// `HOME/.local/share`), then `gstreamer-1.0` next to libgstreamer. `Err`
/// is the note when Qrec can't tell either.
fn default_system_path(inputs: &FilterInputs<'_>) -> Result<String, String> {
    let set = |key: &str| (inputs.env)(key).filter(|value| !value.is_empty());
    let data = set("XDG_DATA_HOME")
        .or_else(|| set("HOME").map(|home| build_filename(&home, &[".local", "share"])))
        .ok_or_else(|| {
            "neither XDG_DATA_HOME nor HOME is set: Qrec leaves GStreamer's plugin folders as \
             they are"
                .to_owned()
        })?;
    let lib = inputs.libgstreamer_dir.ok_or_else(|| {
        "libgstreamer-1.0 isn't among this process's libraries: Qrec can't tell which folder \
         holds GStreamer's plugins and leaves them as they are"
            .to_owned()
    })?;
    let lib = lib.to_str().ok_or_else(|| {
        format!(
            "libgstreamer-1.0's folder ({}) isn't UTF-8: Qrec leaves GStreamer's plugin folders \
             as they are",
            lib.display()
        )
    })?;
    Ok(format!(
        "{}:{}",
        build_filename(&data, &["gstreamer-1.0", "plugins"]),
        build_filename(lib, &["gstreamer-1.0"])
    ))
}

/// GLib's `g_build_filename`, which GStreamer builds its default folders
/// with: the parts joined by one `/`, the first one's trailing slashes and
/// the others' leading and trailing ones dropped.
fn build_filename(first: &str, rest: &[&str]) -> String {
    let mut out = first.trim_end_matches('/').to_owned();
    for part in rest {
        let part = part.trim_matches('/');
        if !part.is_empty() {
            out.push('/');
            out.push_str(part);
        }
    }
    out
}

/// Whether `path` is a copy a Qrec process made: `gst-plugins-<16 hex>`
/// right in one of `roots`.
fn is_copy(path: &Path, roots: &[Root]) -> bool {
    let named = path
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.strip_prefix(COPY_PREFIX))
        .is_some_and(|key| key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit()));
    named
        && path
            .parent()
            .is_some_and(|parent| roots.iter().any(|root| root.dir == parent))
}

/// "a", "a and b", "a, b and c".
fn names(list: &[&str]) -> String {
    match list {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The copy of `source` in `root`: `gst-plugins-` and the first 16 hex
/// digits of the SHA-256 of the folder's path bytes (as listed), a NUL
/// byte (a path holds none, so the path ends there) and its inode number
/// (`st_ino`) in decimal. One copy per folder, also when two systems that
/// share `$HOME` (a distrobox, a toolbox) have one at the same path: the
/// container's folder has another inode than the host's. Not the device
/// number: an overlay (a container's root on overlayfs or fuse-overlayfs)
/// takes a free anonymous one each time it is mounted, which would give
/// every container start a new copy whose plugins GStreamer rescans, while
/// the folder's inode (its image layer's, or its copy-up's) stays the same
/// across starts. Never its contents: a new name would give every plugin
/// in it a new file name, which GStreamer rescans.
pub fn mirror_dir(root: &Path, source: &Path, ino: u64) -> PathBuf {
    let mut key = source.as_os_str().as_bytes().to_vec();
    key.push(0);
    key.extend_from_slice(ino.to_string().as_bytes());
    root.join(format!("{COPY_PREFIX}{}", &sha256_hex(&key)[..16]))
}

/// The folder of the libgstreamer-1.0 this process mapped, from
/// `/proc/self/maps`: the kernel prints the resolved path, the same folder
/// GStreamer finds with `dladdr` and `realpath` for its default plugin
/// folder. A line's path starts at its first `/` (the fields before it
/// have none) and may hold spaces; ` (deleted)` (upgraded while the
/// process runs) is dropped.
pub fn libgstreamer_dir(maps: &[u8]) -> Option<PathBuf> {
    maps.split(|&b| b == b'\n').find_map(|line| {
        let path = &line[line.iter().position(|&b| b == b'/')?..];
        let path = Path::new(OsStr::from_bytes(
            path.strip_suffix(b" (deleted)").unwrap_or(path),
        ));
        path.file_name()?
            .as_bytes()
            .starts_with(b"libgstreamer-1.0.so")
            .then(|| path.parent().map(Path::to_path_buf))
            .flatten()
    })
}

/// Builds each [`Mirror`]'s copy with `sync`, in its first folder that
/// takes it; when none does, the entry goes back to its source, with a
/// note saying GStreamer will scan the probers. A variable with at least
/// one copy built becomes an [`EnvChange`]; every copy gets a note.
pub fn resolve(
    plan: PluginPlan,
    sync: &mut dyn FnMut(&Mirror, &CopyDir) -> io::Result<SyncStats>,
) -> GpuEnvPlan {
    let mut out = GpuEnvPlan {
        changes: Vec::new(),
        notes: plan.notes,
    };
    for var in plan.vars {
        let mut replaced = false;
        let mut list: Vec<String> = Vec::with_capacity(var.entries.len());
        for entry in var.entries {
            let mirror = match entry {
                Entry::Keep(text) => {
                    list.push(text);
                    continue;
                }
                Entry::Mirror(mirror) => mirror,
            };
            let source = mirror.source.to_string_lossy();
            let probers = names(&mirror.left_out);
            let mut failed: Vec<String> = Vec::new();
            let built = mirror.dirs.iter().find(|dir| match sync(&mirror, dir) {
                Ok(_) => true,
                Err(e) => {
                    failed.push(format!("{}: {e}", dir.path.display()));
                    false
                }
            });
            match built {
                Some(dir) => {
                    let dir = dir.path.to_string_lossy().into_owned();
                    let fallback = if failed.is_empty() {
                        String::new()
                    } else {
                        format!(" (can't build {})", failed.join("; "))
                    };
                    out.notes.push(format!(
                        "GStreamer scans {dir}: {source} without {probers}, GPU probers Qrec \
                         doesn't use{fallback}"
                    ));
                    list.push(dir);
                    replaced = true;
                }
                None => {
                    out.notes.push(format!(
                        "can't build a copy of {source} without the GPU probers ({}): GStreamer \
                         will scan {probers}, GPU probers that can stall its plugin scan",
                        failed.join("; ")
                    ));
                    list.push(source.into_owned());
                }
            }
        }
        if replaced {
            out.changes.push(EnvChange {
                key: var.key.into(),
                value: list.join(":"),
                previous: var.previous,
            });
        }
    }
    out
}

/// Brings the copy in `dir` in line with `mirror`: a symlink
/// `<dir>/<name>` → `<source>/<name>` (the source as listed) for each kept
/// name, then every other entry removed. Links come before removals, so a
/// scan running meanwhile never misses a plugin it needs, and every step
/// converges whoever runs it, so two processes starting at once leave the
/// same copy. A wrong entry is replaced atomically (a temporary link
/// renamed over it); a real folder in the copy is an error, never removed.
///
/// Nothing is written before the copy's root and the copy pass `lstat`
/// checks, so no one else can put a plugin where GStreamer will look: the
/// runtime root as A§8.2 checks Qrec's runtime folder
/// ([`paths::ensure_private_dir`]: a real folder of this user, mode exactly
/// 0700), the cache's root and the copy as real folders of this user that
/// others can't write to ([`ensure_own_dir`]; group-writable is fine, for
/// the user-private groups that umask 002 serves). Each is created 0700
/// when missing; one that fails is refused, never repaired.
pub fn sync(mirror: &Mirror, dir: &CopyDir) -> io::Result<SyncStats> {
    let uid = rustix::process::getuid().as_raw();
    let root = dir
        .path
        .parent()
        .ok_or_else(|| io::Error::other("a copy needs a parent folder"))?;
    if dir.runtime {
        paths::ensure_private_dir(root, uid).map_err(|e| io::Error::other(e.message))?;
    } else {
        ensure_own_dir(root, uid, true)?;
    }
    ensure_own_dir(&dir.path, uid, false)?;
    let dir = dir.path.as_path();
    let mut stats = SyncStats::default();
    for name in &mirror.keep {
        let link = dir.join(name);
        let target = mirror.source.join(name);
        if points_at(&link, &target) {
            continue;
        }
        match symlink(&target, &link) {
            Ok(()) => {
                stats.created += 1;
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(about(name.to_string_lossy(), e)),
        }
        // Another process may just have made it right.
        if points_at(&link, &target) {
            continue;
        }
        replace_link(&target, &link, &temp_link(root))
            .map_err(|e| about(name.to_string_lossy(), e))?;
        stats.replaced += 1;
    }
    let names = fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<io::Result<Vec<OsString>>>()?;
    for name in names.iter().filter(|name| !mirror.keep.contains(*name)) {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => stats.removed += 1,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(about(name.to_string_lossy(), e)),
        }
    }
    Ok(stats)
}

/// `e`, saying what it is about: an entry of the copy, or its parent.
fn about(what: impl std::fmt::Display, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{what}: {e}"))
}

/// Whether `link` is a symlink to `target`.
fn points_at(link: &Path, target: &Path) -> bool {
    fs::read_link(link).is_ok_and(|current| current.as_path() == target)
}

/// Creates `dir` with mode 0700 unless something is there (with its missing
/// parents when `parents` is set), then `lstat`s it: a real folder (not a
/// symlink) of `uid` that others can't write to, or an error that refuses
/// it.
fn ensure_own_dir(dir: &Path, uid: u32, parents: bool) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let create = fs::DirBuilder::new()
                .recursive(parents)
                .mode(0o700)
                .create(dir);
            match create {
                Ok(()) => {
                    // The umask may have cleared bits of the mode asked for.
                    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                        .map_err(|e| about(format!("can't chmod {}", dir.display()), e))?;
                }
                // Another process made it meanwhile: checked below.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(about(format!("can't create {}", dir.display()), e)),
            }
        }
        Err(e) => return Err(about(format!("can't inspect {}", dir.display()), e)),
    }
    let meta = fs::symlink_metadata(dir)
        .map_err(|e| about(format!("can't inspect {}", dir.display()), e))?;
    let refuse = |why: String| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to use {}: {why}", dir.display()),
        )
    };
    if meta.file_type().is_symlink() {
        return Err(refuse("it is a symlink".into()));
    }
    if !meta.is_dir() {
        return Err(refuse("it is not a directory".into()));
    }
    if meta.uid() != uid {
        return Err(refuse(format!(
            "it belongs to uid {}, not {uid}",
            meta.uid()
        )));
    }
    let mode = meta.mode() & 0o777;
    if mode & 0o002 != 0 {
        return Err(refuse(format!("anyone may write to it (mode {mode:04o})")));
    }
    Ok(())
}

/// Each attempt's temporary link gets a name of its own: pids repeat
/// across starts (in containers), and a crash can leave one behind.
static ATTEMPTS: AtomicU64 = AtomicU64::new(0);

/// A new temporary link name in `root` ([`TEMP_PREFIX`], this pid and the
/// attempt's number).
fn temp_link(root: &Path) -> PathBuf {
    root.join(format!(
        "{TEMP_PREFIX}{}-{}",
        std::process::id(),
        ATTEMPTS.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Points `link` at `target` atomically: a symlink made at `temp` (a
/// leftover there goes first), renamed over `link`. A real folder at
/// `link` makes the rename fail.
fn replace_link(target: &Path, link: &Path, temp: &Path) -> io::Result<()> {
    match fs::remove_file(temp) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    symlink(target, temp)?;
    fs::rename(temp, link).inspect_err(|_| {
        let _ = fs::remove_file(temp);
    })
}

/// [`resolve`]`(`[`plan`]`(inputs))`, building each copy with [`sync`]
/// when `build` is set; otherwise nothing is written, and the plan reads as
/// if every copy had been built (a process with other threads, whose
/// variables stay as they are anyway).
pub fn prepare_with(inputs: &FilterInputs<'_>, build: bool) -> GpuEnvPlan {
    let plan = plan(inputs);
    if build {
        resolve(plan, &mut sync)
    } else {
        resolve(plan, &mut |_, _| Ok(SyncStats::default()))
    }
}

/// [`prepare_with`] for this process: its environment, the folder of the
/// libgstreamer it mapped (read only when neither system path variable is
/// set) and the real folders. A plugin variable that isn't UTF-8, or, when
/// GStreamer's default applies, an `XDG_DATA_HOME` or `HOME` that isn't,
/// leaves everything as it is, noted.
pub fn prepare(build: bool) -> GpuEnvPlan {
    let unset = |key: &str| std::env::var_os(key).is_none();
    let default = unset(PLUGIN_SYSTEM_PATH) && unset("GST_PLUGIN_SYSTEM_PATH");
    let mut keys = vec![
        PLUGIN_PATH,
        "GST_PLUGIN_PATH",
        PLUGIN_SYSTEM_PATH,
        "GST_PLUGIN_SYSTEM_PATH",
    ];
    if default {
        keys.extend(["XDG_DATA_HOME", "HOME"]);
    }
    let not_utf8 = keys
        .into_iter()
        .find(|key| std::env::var_os(key).is_some_and(|value| value.to_str().is_none()));
    if let Some(key) = not_utf8 {
        return GpuEnvPlan {
            changes: Vec::new(),
            notes: vec![format!(
                "{key} isn't UTF-8: Qrec leaves GStreamer's plugin folders as they are"
            )],
        };
    }
    let lib = if default {
        fs::read("/proc/self/maps")
            .ok()
            .and_then(|maps| libgstreamer_dir(&maps))
    } else {
        None
    };
    let env = |key: &str| std::env::var(key).ok();
    prepare_with(
        &FilterInputs {
            env: &env,
            libgstreamer_dir: lib.as_deref(),
            list: &list_folder,
        },
        build,
    )
}

/// A folder's inode and entry names; `None` when it isn't a folder this
/// process can list.
fn list_folder(path: &Path) -> Option<Folder> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_dir() {
        return None;
    }
    let names = fs::read_dir(path)
        .ok()?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<io::Result<BTreeSet<OsString>>>()
        .ok()?;
    Some(Folder {
        ino: meta.ino(),
        names,
    })
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use proptest::prelude::*;

    use super::*;
    use crate::gpu::GpuReport;

    /// An environment of `vars`.
    fn env_of(vars: Vec<(String, String)>) -> impl Fn(&str) -> Option<String> {
        move |key: &str| vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    fn owned(vars: &[(&str, &str)]) -> Vec<(String, String)> {
        vars.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    /// A folder's entries, sorted.
    fn listing(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The copy [`plan`] gives `source` in `root`, from its real inode.
    fn copy_of(root: &Path, source: &Path) -> PathBuf {
        mirror_dir(root, source, fs::metadata(source).unwrap().ino())
    }

    /// Real folders, as [`prepare`] lists them, with `vars`.
    fn prepare_in(vars: &[(&str, &str)], build: bool) -> GpuEnvPlan {
        let env = env_of(owned(vars));
        prepare_with(
            &FilterInputs {
                env: &env,
                libgstreamer_dir: None,
                list: &list_folder,
            },
            build,
        )
    }

    #[test]
    fn libgstreamer_dir_comes_from_the_process_maps() {
        let line = |path: &str| {
            format!(
                "7f3a1c000000-7f3a1c02a000 r--p 00000000 103:02 1311234                    {path}\n"
            )
        };
        let found = [
            ("/usr/lib/libgstreamer-1.0.so.0.2810.0", "/usr/lib"),
            (
                "/usr/lib/x86_64-linux-gnu/libgstreamer-1.0.so.0.2802.0",
                "/usr/lib/x86_64-linux-gnu",
            ),
            ("/usr/lib64/libgstreamer-1.0.so.0.2808.0", "/usr/lib64"),
            (
                "/nix/store/d1c7f3adydbkvryxinicg78gs6rlcz1p-gstreamer-1.26.11/lib/libgstreamer-1.0.so.0.2611.0",
                "/nix/store/d1c7f3adydbkvryxinicg78gs6rlcz1p-gstreamer-1.26.11/lib",
            ),
            // Upgraded while the process runs.
            (
                "/usr/lib/libgstreamer-1.0.so.0.2810.0 (deleted)",
                "/usr/lib",
            ),
            (
                "/home/u/my gst/lib/libgstreamer-1.0.so.0",
                "/home/u/my gst/lib",
            ),
        ];
        for (path, dir) in found {
            let maps = [
                "55d0c4a00000-55d0c4a21000 rw-p 00000000 00:00 0                          [heap]\n"
                    .to_owned(),
                line("/usr/lib/libc.so.6"),
                line(path),
                line("/usr/lib/libgstbase-1.0.so.0.2810.0"),
                "7ffd2b1f6000-7ffd2b1f8000 r-xp 00000000 00:00 0                          [vdso]"
                    .to_owned(),
            ]
            .concat();
            assert_eq!(
                libgstreamer_dir(maps.as_bytes()).as_deref(),
                Some(Path::new(dir)),
                "{path}"
            );
        }
        let none = [
            "55d0c4a00000-55d0c4a21000 rw-p 00000000 00:00 0                          [heap]\n"
                .to_owned(),
            "7ffd2b1f6000-7ffd2b1f8000 r-xp 00000000 00:00 0                          [vdso]\n"
                .to_owned(),
            line("/usr/lib/libc.so.6"),
            line("/opt/gst/lib/libgstreamer-full-1.0.so"),
            line("/memfd:x (deleted)"),
        ]
        .concat();
        assert_eq!(libgstreamer_dir(none.as_bytes()), None);
        assert_eq!(libgstreamer_dir(b""), None);
    }

    /// A copy's name is the folder's path and inode, pinned: changing how
    /// it is computed renames every copy, and GStreamer rescans every
    /// plugin in them. Each name is, for example,
    /// `printf '%s\0%s' /usr/lib/gstreamer-1.0 1310721 | sha256sum | cut -c1-16`.
    #[test]
    fn copy_names_are_stable() {
        let root = Path::new("/c/qrec");
        for (source, ino, name) in [
            ("/usr/lib/gstreamer-1.0", 1_310_721, "74b3fcedeeec4a39"),
            (
                "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
                3_932_162,
                "58d525c8211519fc",
            ),
            ("/usr/lib64/gstreamer-1.0", 256, "325258c6f9d6bf7a"),
            // The same path in a distrobox sharing $HOME: another folder,
            // another inode, another copy.
            ("/usr/lib/gstreamer-1.0", 25_165_891, "aab4844c12134118"),
        ] {
            assert_eq!(
                mirror_dir(root, Path::new(source), ino),
                root.join(format!("gst-plugins-{name}")),
                "{source} {ino}"
            );
        }
        // The NUL keeps a path's last digits apart from the inode's.
        assert_ne!(
            mirror_dir(root, Path::new("/opt/gst1"), 23),
            mirror_dir(root, Path::new("/opt/gst"), 123)
        );
        assert_eq!(names(&[]), "");
        assert_eq!(names(&["a"]), "a");
        assert_eq!(names(&["a", "b"]), "a and b");
        assert_eq!(names(&["a", "b", "c"]), "a, b and c");
        assert_eq!(
            build_filename("/home/u/", &[".local", "share"]),
            "/home/u/.local/share"
        );
        assert_eq!(build_filename("/", &["gstreamer-1.0"]), "/gstreamer-1.0");
        assert_eq!(
            build_filename("/data//u//", &["/gstreamer-1.0/", "plugins"]),
            "/data//u/gstreamer-1.0/plugins"
        );
    }

    /// One machine of [`plugin_paths_per_machine`].
    struct Machine {
        name: &'static str,
        vars: Vec<(String, String)>,
        /// libgstreamer's folder, from `/proc/self/maps`.
        lib: Option<&'static str>,
        /// The folders `list` finds, with their entries.
        folders: Vec<(String, Vec<&'static str>)>,
        /// Folders where `sync` fails (a read-only cache).
        read_only: Vec<&'static str>,
    }

    impl Machine {
        fn new(name: &'static str, vars: &[(&str, &str)]) -> Self {
            Self {
                name,
                vars: owned(vars),
                lib: None,
                folders: Vec::new(),
                read_only: Vec::new(),
            }
        }

        fn lib(mut self, dir: &'static str) -> Self {
            self.lib = Some(dir);
            self
        }

        fn folder(mut self, dir: &str, names: &[&'static str]) -> Self {
            self.folders.push((dir.to_owned(), names.to_vec()));
            self
        }

        fn read_only(mut self, root: &'static str) -> Self {
            self.read_only.push(root);
            self
        }

        /// What `list` says of `path`: the i-th folder is inode 100 + i.
        fn list(&self, path: &Path) -> Option<Folder> {
            let i = self
                .folders
                .iter()
                .position(|(dir, _)| Path::new(dir) == path)?;
            Some(Folder {
                ino: 100 + i as u64,
                names: self.folders[i].1.iter().map(OsString::from).collect(),
            })
        }
    }

    const HOME: (&str, &str) = ("HOME", "/home/u");
    const RUNTIME: (&str, &str) = ("XDG_RUNTIME_DIR", "/run/user/1000");
    const ARCH: &str = "/usr/lib/gstreamer-1.0";
    const ARCH_PLUGINS: [&str; 10] = [
        "gst-completion-helper",
        "gst-plugin-scanner",
        "gst-ptp-helper",
        "include",
        "libgstcoreelements.so",
        "libgstnvcodec.so",
        "libgstpython.so",
        "libgstva.so",
        "libgstvulkan.so",
        "python",
    ];
    const DEBIAN: &str = "/usr/lib/x86_64-linux-gnu/gstreamer-1.0";

    fn machines() -> Vec<Machine> {
        // What the Arch machine's copy is called, for the process it starts.
        let arch_copy = mirror_dir(Path::new("/home/u/.cache/qrec"), Path::new(ARCH), 100);
        let arch_copy = arch_copy.to_string_lossy().into_owned();
        let inherited = format!("/home/u/.local/share/gstreamer-1.0/plugins:{arch_copy}");
        let arch_kept: Vec<&str> = ARCH_PLUGINS
            .into_iter()
            .filter(|name| !DENIED.contains(name))
            .collect();
        vec![
            Machine::new(
                "Arch: nvcodec and vulkan (gst-plugins-bad-libs), python (GES)",
                &[HOME, RUNTIME],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS),
            Machine::new(
                "Ubuntu 26.04: hip, nvcodec, qsv and vulkan (-bad), vaapi (gstreamer1.0-vaapi)",
                &[HOME, RUNTIME],
            )
            .lib("/usr/lib/x86_64-linux-gnu")
            .folder(
                DEBIAN,
                &[
                    "include",
                    "libgstcoreelements.so",
                    "libgsthip.so",
                    "libgstnvcodec.so",
                    "libgstqsv.so",
                    "libgstva.so",
                    "libgstvaapi.so",
                    "libgstvulkan.so",
                ],
            ),
            Machine::new(
                "Debian testing: hip, msdk, nvcodec and qsv (-bad)",
                &[HOME, RUNTIME],
            )
            .lib("/usr/lib/x86_64-linux-gnu")
            .folder(
                DEBIAN,
                &[
                    "include",
                    "libgstcoreelements.so",
                    "libgsthip.so",
                    "libgstmsdk.so",
                    "libgstnvcodec.so",
                    "libgstqsv.so",
                    "libgstva.so",
                ],
            ),
            Machine::new(
                "Fedora's layout, no prober: nothing changes",
                &[HOME, RUNTIME],
            )
            .lib("/usr/lib64")
            .folder(
                "/usr/lib64/gstreamer-1.0",
                &["libgstcoreelements.so", "libgstva.so"],
            ),
            // The wrapper sets the system path to the package's folders and
            // unsets GST_PLUGIN_PATH_1_0 and GST_PLUGIN_PATH (flake.nix), so
            // no user plugin path reaches the package.
            Machine::new(
                "the Nix package: its wrapper's folders hold no prober",
                &[
                    HOME,
                    (
                        "GST_PLUGIN_SYSTEM_PATH_1_0",
                        "/nix/store/d1c7-gstreamer-1.26.11/lib/gstreamer-1.0:\
                         /nix/store/zana-gst-plugins-bad-qrec-1.26.11/lib/gstreamer-1.0",
                    ),
                ],
            )
            .folder(
                "/nix/store/d1c7-gstreamer-1.26.11/lib/gstreamer-1.0",
                &["libgstcoreelements.so", "libgstcoretracers.so"],
            )
            .folder(
                "/nix/store/zana-gst-plugins-bad-qrec-1.26.11/lib/gstreamer-1.0",
                &["libgstva.so"],
            ),
            Machine::new(
                "XDG_DATA_HOME names the user's plugin folder (with GLib's slashes)",
                &[HOME, RUNTIME, ("XDG_DATA_HOME", "/data/u/")],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS),
            Machine::new(
                "the user's GST_PLUGIN_PATH_1_0: empty, relative and missing entries stay",
                &[
                    HOME,
                    RUNTIME,
                    (
                        "GST_PLUGIN_PATH_1_0",
                        "/opt/gst/lib/gstreamer-1.0::relative/dir:/missing",
                    ),
                ],
            )
            .lib("/usr/lib64")
            .folder(
                "/opt/gst/lib/gstreamer-1.0",
                &["libgstfoo.so", "libgstnvcodec.so"],
            )
            .folder("/usr/lib64/gstreamer-1.0", &["libgstcoreelements.so"]),
            Machine::new(
                "a Flatpak runtime: the unsuffixed GST_PLUGIN_SYSTEM_PATH, no \"was\"",
                &[
                    HOME,
                    RUNTIME,
                    (
                        "GST_PLUGIN_SYSTEM_PATH",
                        "/app/lib/gstreamer-1.0:/usr/lib/extensions/gstreamer-1.0:\
                         /usr/lib/x86_64-linux-gnu/codecs-extra/lib/gstreamer-1.0:\
                         /usr/lib/x86_64-linux-gnu/gstreamer-1.0",
                    ),
                ],
            )
            .folder("/usr/lib/extensions/gstreamer-1.0", &[])
            .folder(
                "/usr/lib/x86_64-linux-gnu/codecs-extra/lib/gstreamer-1.0",
                &["libgstlibav.so"],
            )
            .folder(
                DEBIAN,
                &[
                    "libgstcoreelements.so",
                    "libgsthip.so",
                    "libgstnvcodec.so",
                    "libgstqsv.so",
                    "libgstva.so",
                    "libgstvulkan.so",
                ],
            ),
            Machine::new(
                "the AppImage: its bundle holds no prober",
                &[
                    HOME,
                    RUNTIME,
                    (
                        "GST_PLUGIN_SYSTEM_PATH_1_0",
                        "/tmp/.mount_Qrec1a2b3c/lib/gstreamer-1.0",
                    ),
                ],
            )
            .folder(
                "/tmp/.mount_Qrec1a2b3c/lib/gstreamer-1.0",
                &["libgstcoreelements.so", "libgstva.so"],
            ),
            Machine::new(
                "started by another Qrec process on Arch: its copy stays",
                &[
                    HOME,
                    RUNTIME,
                    ("GST_PLUGIN_SYSTEM_PATH_1_0", inherited.as_str()),
                ],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS)
            .folder(&arch_copy, &arch_kept),
            Machine::new(
                "a copy an older Qrec made still holds a prober: copied again",
                &[
                    HOME,
                    RUNTIME,
                    (
                        "GST_PLUGIN_SYSTEM_PATH_1_0",
                        "/home/u/.cache/qrec/gst-plugins-0123456789abcdef",
                    ),
                ],
            )
            .folder(
                "/home/u/.cache/qrec/gst-plugins-0123456789abcdef",
                &["libgstcoreelements.so", "libgstvaapi.so"],
            ),
            Machine::new(
                "no HOME: the copy goes to the runtime folder",
                &[RUNTIME, ("XDG_DATA_HOME", "/data/u")],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS),
            Machine::new(
                "no HOME and no runtime folder: no copy",
                &[
                    ("XDG_DATA_HOME", "/data/u"),
                    ("XDG_CACHE_HOME", "relative/cache"),
                ],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS),
            Machine::new(
                "no libgstreamer among the process's libraries",
                &[HOME, RUNTIME],
            )
            .folder(ARCH, &ARCH_PLUGINS),
            Machine::new("neither XDG_DATA_HOME nor HOME", &[RUNTIME])
                .lib("/usr/lib")
                .folder(ARCH, &ARCH_PLUGINS),
            Machine::new(
                "GST_PLUGIN_SYSTEM_PATH_1_0 set but empty: GStreamer scans no system folder",
                &[
                    HOME,
                    RUNTIME,
                    ("GST_PLUGIN_SYSTEM_PATH_1_0", ""),
                    ("GST_PLUGIN_SYSTEM_PATH", ARCH),
                ],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS),
            Machine::new(
                "the cache can't hold the copy: the runtime folder does",
                &[HOME, RUNTIME],
            )
            .lib("/usr/lib")
            .folder(ARCH, &ARCH_PLUGINS)
            .read_only("/home/u/.cache"),
            Machine::new("neither can: GStreamer scans the probers", &[HOME, RUNTIME])
                .lib("/usr/lib")
                .folder(ARCH, &ARCH_PLUGINS)
                .read_only("/home/u/.cache")
                .read_only("/run/user/1000"),
        ]
    }

    /// Per machine: the report's lines (as `qrec doctor` and the logs print
    /// them) and what each copy built links to. No temp paths: `sync` is a
    /// fake.
    #[test]
    fn plugin_paths_per_machine() {
        let mut out = String::new();
        for machine in machines() {
            let env = env_of(machine.vars.clone());
            let list = |path: &Path| machine.list(path);
            let plan = plan(&FilterInputs {
                env: &env,
                libgstreamer_dir: machine.lib.map(Path::new),
                list: &list,
            });
            let mut copies = Vec::new();
            let result = resolve(plan, &mut |mirror, dir| {
                if machine
                    .read_only
                    .iter()
                    .any(|root| dir.path.starts_with(root))
                {
                    return Err(io::Error::from(io::ErrorKind::PermissionDenied));
                }
                let keep: Vec<String> = mirror
                    .keep
                    .iter()
                    .map(|name| name.to_string_lossy().into_owned())
                    .collect();
                copies.push(format!(
                    "{} links to {}",
                    dir.path.display(),
                    keep.join(", ")
                ));
                Ok(SyncStats::default())
            });
            let report = GpuReport {
                nodes: Vec::new(),
                choice: None,
                changes: result.changes,
                notes: result.notes,
                applied: true,
            };
            let _ = writeln!(out, "=== {}", machine.name);
            for line in report.lines() {
                let _ = writeln!(out, "{line}");
            }
            for copy in copies {
                let _ = writeln!(out, "  {copy}");
            }
            out.push('\n');
        }
        insta::assert_snapshot!("plugin_paths_per_machine", out);
    }

    /// The source of [`sync_builds_repairs_and_prunes`]: plugins, a prober
    /// and Vulkan's plugin, folders and an executable.
    fn arch_like(root: &Path) -> PathBuf {
        let plugins = root.join("plugins");
        fs::create_dir_all(plugins.join("include")).unwrap();
        fs::create_dir_all(plugins.join("python")).unwrap();
        for name in [
            "libgstcoreelements.so",
            "libgstnvcodec.so",
            "libgstvulkan.so",
        ] {
            fs::write(plugins.join(name), "").unwrap();
        }
        let scanner = plugins.join("gst-plugin-scanner");
        fs::write(&scanner, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&scanner, fs::Permissions::from_mode(0o755)).unwrap();
        plugins
    }

    /// The copy gets a link to each kept entry and loses everything else:
    /// a wrong link and a regular file are replaced, a dangling link and a
    /// prober's link (from an older list) removed. A second sync finds
    /// nothing to do, and no temporary link is left.
    #[test]
    fn sync_builds_repairs_and_prunes() {
        let tmp = tempfile::tempdir().unwrap();
        let plugins = arch_like(tmp.path());
        let root = tmp.path().join("cache/qrec");
        let copy = copy_of(&root, &plugins);
        fs::create_dir_all(&copy).unwrap();
        symlink(
            "/elsewhere/libgstcoreelements.so",
            copy.join("libgstcoreelements.so"),
        )
        .unwrap();
        fs::write(copy.join("python"), "").unwrap();
        symlink(plugins.join("libgstold.so"), copy.join("libgstold.so")).unwrap();
        symlink(
            plugins.join("libgstnvcodec.so"),
            copy.join("libgstnvcodec.so"),
        )
        .unwrap();

        let cache = tmp.path().join("cache");
        let env = env_of(owned(&[
            ("XDG_CACHE_HOME", &*cache.to_string_lossy()),
            ("GST_PLUGIN_SYSTEM_PATH_1_0", &*plugins.to_string_lossy()),
        ]));
        let plan = plan(&FilterInputs {
            env: &env,
            libgstreamer_dir: None,
            list: &list_folder,
        });
        let [var] = plan.vars.as_slice() else {
            panic!("{plan:?}");
        };
        let [Entry::Mirror(mirror)] = var.entries.as_slice() else {
            panic!("{plan:?}");
        };
        let [dir] = mirror.dirs.as_slice() else {
            panic!("{mirror:?}");
        };
        assert_eq!(
            dir,
            &CopyDir {
                path: copy.clone(),
                runtime: false
            }
        );
        assert_eq!(mirror.left_out, ["libgstnvcodec.so", "libgstvulkan.so"]);

        let stats = sync(mirror, dir).unwrap();
        let kept = [
            "gst-plugin-scanner",
            "include",
            "libgstcoreelements.so",
            "python",
        ];
        assert_eq!(listing(&copy), kept);
        for name in kept {
            assert_eq!(fs::read_link(copy.join(name)).unwrap(), plugins.join(name));
        }
        assert_eq!(
            stats,
            SyncStats {
                created: 2,
                replaced: 2,
                removed: 2
            }
        );
        assert_eq!(sync(mirror, dir).unwrap(), SyncStats::default());
        assert_eq!(listing(&copy), kept);
        assert_eq!(
            listing(&root),
            [copy.file_name().unwrap().to_string_lossy()]
        );
    }

    /// A temporary link a crash left under the name an attempt takes goes
    /// first; each attempt takes a new name.
    #[test]
    fn a_leftover_temporary_link_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("libgstva.so");
        symlink("/wrong/libgstva.so", &link).unwrap();
        let temp = temp_link(tmp.path());
        assert_ne!(temp, temp_link(tmp.path()));
        let name = temp.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with(&format!(".gst-plugins-link-{}-", std::process::id())),
            "{name}"
        );
        fs::write(&temp, "left by a crash").unwrap();
        replace_link(Path::new("/right/libgstva.so"), &link, &temp).unwrap();
        assert_eq!(
            fs::read_link(&link).unwrap(),
            Path::new("/right/libgstva.so")
        );
        assert!(fs::symlink_metadata(&temp).is_err(), "the leftover is gone");
        symlink("/older/target", &temp).unwrap();
        replace_link(Path::new("/right/again.so"), &link, &temp).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("/right/again.so"));
        assert_eq!(listing(tmp.path()), ["libgstva.so"]);
    }

    /// `<cache>/qrec` is a file: the copy goes to `$XDG_RUNTIME_DIR/qrec`
    /// (created 0700, as A§8.2 wants Qrec's runtime folder; the copy too),
    /// and without a runtime folder the source stays, with a note saying
    /// GStreamer will scan the probers.
    #[test]
    fn a_copy_that_cannot_be_built_leaves_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let plugins = arch_like(tmp.path());
        let cache = tmp.path().join("cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("qrec"), "not a folder").unwrap();
        let cache = cache.to_string_lossy().into_owned();
        let plugins_text = plugins.to_string_lossy().into_owned();

        let plan = prepare_in(
            &[
                ("XDG_CACHE_HOME", cache.as_str()),
                ("GST_PLUGIN_SYSTEM_PATH_1_0", plugins_text.as_str()),
            ],
            true,
        );
        assert!(plan.changes.is_empty(), "{plan:?}");
        let [note] = plan.notes.as_slice() else {
            panic!("{plan:?}");
        };
        assert!(
            note.starts_with(&format!(
                "can't build a copy of {plugins_text} without the GPU probers ("
            )) && note.contains(&format!(
                "refusing to use {cache}/qrec: it is not a directory"
            )) && note.ends_with(
                "): GStreamer will scan libgstnvcodec.so and libgstvulkan.so, GPU probers \
                     that can stall its plugin scan"
            ),
            "{note}"
        );

        let runtime = tmp.path().join("run");
        fs::create_dir(&runtime).unwrap();
        let plan = prepare_in(
            &[
                ("XDG_CACHE_HOME", cache.as_str()),
                ("XDG_RUNTIME_DIR", &*runtime.to_string_lossy()),
                ("GST_PLUGIN_SYSTEM_PATH_1_0", plugins_text.as_str()),
            ],
            true,
        );
        let copy = copy_of(&runtime.join("qrec"), &plugins);
        assert_eq!(
            plan.changes,
            [EnvChange {
                key: PLUGIN_SYSTEM_PATH.into(),
                value: copy.to_string_lossy().into_owned(),
                previous: Some(plugins_text.clone()),
            }]
        );
        let [note] = plan.notes.as_slice() else {
            panic!("{plan:?}");
        };
        assert!(
            note.starts_with(&format!("GStreamer scans {}: ", copy.display()))
                && note.contains(" (can't build "),
            "{note}"
        );
        assert_eq!(
            listing(&copy),
            [
                "gst-plugin-scanner",
                "include",
                "libgstcoreelements.so",
                "python"
            ]
        );
        for dir in [runtime.join("qrec"), copy] {
            let mode = fs::metadata(&dir).unwrap().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", dir.display());
        }
    }

    /// A folder for copies that someone else could write to is refused
    /// before anything is written in it (A§8.2's `lstat` check): a symlink,
    /// a runtime folder whose mode isn't exactly 0700, a cache folder or a
    /// copy anyone may write to. The copy goes to the next folder, else the
    /// source stays; nothing is repaired, and nothing lands where a symlink
    /// points.
    #[test]
    fn a_copy_never_goes_where_others_could_write() {
        let tmp = tempfile::tempdir().unwrap();
        let plugins = arch_like(tmp.path());
        let plugins_text = plugins.to_string_lossy().into_owned();
        let elsewhere = tmp.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let mode_of = |dir: &Path| fs::symlink_metadata(dir).unwrap().mode() & 0o777;
        let chmod = |dir: &Path, mode: u32| {
            fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
        };
        // Each case in fresh folders: the cache's and the runtime's.
        let run = |case: &str, setup: &dyn Fn(&Path, &Path)| {
            let base = tmp.path().join(case);
            let (cache, runtime) = (base.join("cache"), base.join("run"));
            fs::create_dir_all(&cache).unwrap();
            fs::create_dir_all(&runtime).unwrap();
            setup(&cache, &runtime);
            let plan = prepare_in(
                &[
                    ("XDG_CACHE_HOME", &*cache.to_string_lossy()),
                    ("XDG_RUNTIME_DIR", &*runtime.to_string_lossy()),
                    ("GST_PLUGIN_SYSTEM_PATH_1_0", plugins_text.as_str()),
                ],
                true,
            );
            (plan, cache.join("qrec"), runtime.join("qrec"))
        };
        let refused = |plan: &GpuEnvPlan, dir: &Path, why: &str| {
            let [note] = plan.notes.as_slice() else {
                panic!("{plan:?}");
            };
            let refusal = format!("refusing to use {}: {why}", dir.display());
            assert!(note.contains(&refusal), "{refusal}\n{note}");
        };

        // The runtime folder is a symlink to another one, or isn't exactly
        // 0700; the cache can't hold the copy (a file there).
        let no_cache = |cache: &Path| fs::write(cache.join("qrec"), "").unwrap();
        let (plan, _, qrec) = run("runtime-symlink", &|cache, runtime| {
            no_cache(cache);
            symlink(&elsewhere, runtime.join("qrec")).unwrap();
        });
        assert!(plan.changes.is_empty(), "{plan:?}");
        refused(&plan, &qrec, "it is a symlink");
        assert!(plan.notes[0].ends_with("GPU probers that can stall its plugin scan"));
        assert!(listing(&elsewhere).is_empty(), "nothing written there");
        for mode in [0o777, 0o755] {
            let (plan, _, qrec) = run(&format!("runtime-{mode:o}"), &|cache, runtime| {
                no_cache(cache);
                fs::create_dir(runtime.join("qrec")).unwrap();
                chmod(&runtime.join("qrec"), mode);
            });
            assert!(plan.changes.is_empty(), "{plan:?}");
            refused(&plan, &qrec, &format!("its mode is {mode:04o}, not 0700"));
            assert_eq!(mode_of(&qrec), mode, "never repaired");
            assert!(listing(&qrec).is_empty(), "nothing written there");
        }

        // The cache's folder is a symlink, or anyone may write to it; a
        // copy is a symlink: the runtime folder takes the copy.
        type Setup<'a> = &'a dyn Fn(&Path);
        let cases: [(&str, Setup, &str); 3] = [
            (
                "cache-symlink",
                &|qrec: &Path| symlink(&elsewhere, qrec).unwrap(),
                "it is a symlink",
            ),
            (
                "cache-777",
                &|qrec: &Path| {
                    fs::create_dir(qrec).unwrap();
                    chmod(qrec, 0o777);
                },
                "anyone may write to it (mode 0777)",
            ),
            (
                "copy-symlink",
                &|qrec: &Path| {
                    fs::create_dir(qrec).unwrap();
                    symlink(&elsewhere, copy_of(qrec, &plugins)).unwrap();
                },
                "it is a symlink",
            ),
        ];
        for (case, setup, why) in cases {
            let (plan, qrec, runtime) = run(case, &|cache, _| setup(&cache.join("qrec")));
            let copy = copy_of(&runtime, &plugins);
            assert_eq!(
                plan.changes,
                [EnvChange {
                    key: PLUGIN_SYSTEM_PATH.into(),
                    value: copy.to_string_lossy().into_owned(),
                    previous: Some(plugins_text.clone()),
                }],
                "{case}"
            );
            let refused_dir = if case == "copy-symlink" {
                copy_of(&qrec, &plugins)
            } else {
                qrec
            };
            refused(&plan, &refused_dir, why);
            assert!(
                listing(&elsewhere).is_empty(),
                "{case}: nothing written there"
            );
        }

        // Another user's folder.
        let mine = tmp.path().join("mine");
        fs::create_dir(&mine).unwrap();
        let uid = rustix::process::getuid().as_raw();
        ensure_own_dir(&mine, uid, false).unwrap();
        let err = ensure_own_dir(&mine, uid.wrapping_add(1), false).unwrap_err();
        assert!(
            err.to_string().ends_with(&format!(
                "it belongs to uid {uid}, not {}",
                uid.wrapping_add(1)
            )),
            "{err}"
        );
    }

    /// A real folder in a copy, under a kept name or another one, is an
    /// error that leaves it there (Qrec never removes a folder); the source
    /// stays in the list, noted.
    #[test]
    fn a_real_directory_in_a_copy_is_an_error() {
        for name in ["libgstcoreelements.so", "stray"] {
            let tmp = tempfile::tempdir().unwrap();
            let plugins = arch_like(tmp.path());
            let cache = tmp.path().join("cache");
            let copy = copy_of(&cache.join("qrec"), &plugins);
            fs::create_dir_all(copy.join(name).join("inside")).unwrap();
            let plan = prepare_in(
                &[
                    ("XDG_CACHE_HOME", &*cache.to_string_lossy()),
                    ("GST_PLUGIN_SYSTEM_PATH_1_0", &*plugins.to_string_lossy()),
                ],
                true,
            );
            assert!(plan.changes.is_empty(), "{name}: {plan:?}");
            assert!(
                plan.notes[0].starts_with("can't build a copy of ")
                    && plan.notes[0].contains(&format!("({}: {name}: ", copy.display())),
                "{name}: {plan:?}"
            );
            assert!(copy.join(name).join("inside").is_dir(), "{name}");
        }
    }

    /// A process with other threads sets no variable (A§8.10), so it builds
    /// no copy either; the plan still says what it would set.
    #[test]
    fn nothing_is_written_while_other_threads_run() {
        let tmp = tempfile::tempdir().unwrap();
        let plugins = arch_like(tmp.path());
        let cache = tmp.path().join("cache");
        let plan = prepare_in(
            &[
                ("XDG_CACHE_HOME", &*cache.to_string_lossy()),
                ("GST_PLUGIN_SYSTEM_PATH_1_0", &*plugins.to_string_lossy()),
            ],
            false,
        );
        assert!(!cache.exists(), "nothing written");
        let copy = copy_of(&cache.join("qrec"), &plugins);
        assert_eq!(
            plan.changes,
            [EnvChange {
                key: PLUGIN_SYSTEM_PATH.into(),
                value: copy.to_string_lossy().into_owned(),
                previous: Some(plugins.to_string_lossy().into_owned()),
            }]
        );
    }

    /// Everything a source folder and a copy's leftovers can be named.
    const POOL: [&str; 15] = [
        "libgsthip.so",
        "libgstmsdk.so",
        "libgstnvcodec.so",
        "libgstqsv.so",
        "libgstvaapi.so",
        "libgstvulkan.so",
        "libgstcoreelements.so",
        "libgstva.so",
        "libgstnvcodec.so.old",
        "libgstvulkan.so.1",
        "include",
        "python",
        "gst-plugin-scanner",
        ".hidden",
        "libgststale.so",
    ];

    /// What a source folder's entry is.
    #[derive(Debug, Clone, Copy)]
    enum Kind {
        File,
        Folder,
        Link,
    }

    /// What a copy holds under a name before the sync.
    #[derive(Debug, Clone, Copy)]
    enum Prior {
        RightLink,
        WrongLink,
        DanglingLink,
        File,
    }

    fn kind() -> impl Strategy<Value = Kind> {
        prop_oneof![Just(Kind::File), Just(Kind::Folder), Just(Kind::Link)]
    }

    fn prior() -> impl Strategy<Value = Prior> {
        prop_oneof![
            Just(Prior::RightLink),
            Just(Prior::WrongLink),
            Just(Prior::DanglingLink),
            Just(Prior::File),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// Whatever the folder holds and whatever an earlier copy left,
        /// the copy links to exactly the folder's entries but the denied
        /// ones, the variable names it, and a second sync changes nothing.
        /// A folder without a denied name changes nothing at all.
        #[test]
        fn a_copy_is_its_folder_without_the_denied_plugins(
            source in proptest::collection::btree_map(
                proptest::sample::select(POOL.to_vec()), kind(), 0..12),
            before in proptest::collection::btree_map(
                proptest::sample::select(POOL.to_vec()), prior(), 0..8),
        ) {
            let tmp = tempfile::tempdir().unwrap();
            let plugins = tmp.path().join("plugins");
            let elsewhere = tmp.path().join("elsewhere");
            fs::create_dir_all(&plugins).unwrap();
            fs::create_dir_all(&elsewhere).unwrap();
            for (name, kind) in &source {
                let path = plugins.join(name);
                match kind {
                    Kind::File => fs::write(&path, "").unwrap(),
                    Kind::Folder => fs::create_dir(&path).unwrap(),
                    Kind::Link => {
                        fs::write(elsewhere.join(name), "").unwrap();
                        symlink(elsewhere.join(name), &path).unwrap();
                    }
                }
            }
            let cache = tmp.path().join("cache");
            let copy = copy_of(&cache.join("qrec"), &plugins);
            fs::create_dir_all(&copy).unwrap();
            for (name, prior) in &before {
                let link = copy.join(name);
                match prior {
                    Prior::RightLink => symlink(plugins.join(name), &link).unwrap(),
                    Prior::WrongLink => symlink(elsewhere.join(name), &link).unwrap(),
                    Prior::DanglingLink => symlink(tmp.path().join("gone").join(name), &link).unwrap(),
                    Prior::File => fs::write(&link, "").unwrap(),
                }
            }
            let vars = [
                ("XDG_CACHE_HOME", cache.to_string_lossy().into_owned()),
                ("GST_PLUGIN_SYSTEM_PATH_1_0", plugins.to_string_lossy().into_owned()),
            ];
            let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let plan = prepare_in(&vars, true);
            let kept: Vec<String> = source
                .keys()
                .filter(|name| !DENIED.contains(name))
                .map(|name| (*name).to_owned())
                .collect();
            if source.keys().all(|name| !DENIED.contains(name)) {
                prop_assert_eq!(plan, GpuEnvPlan::default());
            } else {
                prop_assert_eq!(&listing(&copy), &kept);
                for name in &kept {
                    prop_assert_eq!(fs::read_link(copy.join(name)).unwrap(), plugins.join(name));
                }
                prop_assert_eq!(
                    plan.changes,
                    vec![EnvChange {
                        key: PLUGIN_SYSTEM_PATH.into(),
                        value: copy.to_string_lossy().into_owned(),
                        previous: Some(plugins.to_string_lossy().into_owned()),
                    }]
                );
                let env = env_of(owned(&vars));
                let again = plan_mirror(&env);
                prop_assert_eq!(&again.dirs[0].path, &copy);
                prop_assert_eq!(sync(&again, &again.dirs[0]).unwrap(), SyncStats::default());
                prop_assert_eq!(&listing(&copy), &kept);
            }
        }
    }

    /// The one [`Mirror`] [`plan`] makes with `env` (real folders).
    fn plan_mirror(env: &dyn Fn(&str) -> Option<String>) -> Mirror {
        let plan = plan(&FilterInputs {
            env,
            libgstreamer_dir: None,
            list: &list_folder,
        });
        let mirrors: Vec<&Mirror> = plan
            .vars
            .iter()
            .flat_map(|var| &var.entries)
            .filter_map(|entry| match entry {
                Entry::Mirror(mirror) => Some(mirror),
                Entry::Keep(_) => None,
            })
            .collect();
        match mirrors.as_slice() {
            [mirror] => (*mirror).clone(),
            other => panic!("{other:?}"),
        }
    }

    /// The packages leave out the denied plugins when they are built, so
    /// the copy has nothing to do in them: flake.nix's
    /// `gstPluginsBadFiltered` skips exactly [`DENIED`] (its one
    /// `libgst… ) ;;` case line), and the AppImage's `DROP_GST_PLUGINS`
    /// (packaging/appimage/build.sh) holds each of them, gst-python too. A
    /// file that isn't there (a source tree without the packaging) is
    /// skipped.
    #[test]
    fn the_packages_leave_out_the_denied_plugins() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |file: &str| {
            let path = repo.join(file);
            let text = fs::read_to_string(&path).ok();
            if text.is_none() {
                eprintln!("{} isn't there: not checked", path.display());
            }
            text
        };
        if let Some(flake) = read("flake.nix") {
            let lines: Vec<&str> = flake
                .lines()
                .map(str::trim)
                .filter(|line| line.starts_with("libgst") && line.ends_with(") ;;"))
                .collect();
            let [line] = lines.as_slice() else {
                panic!("flake.nix has one case line of plugins to skip: {lines:?}");
            };
            let skipped: Vec<&str> = line
                .trim_end_matches(") ;;")
                .split('|')
                .map(str::trim)
                .collect();
            assert_eq!(skipped, DENIED, "flake.nix's gstPluginsBadFiltered");
        }
        if let Some(build) = read("packaging/appimage/build.sh") {
            let lines: Vec<&str> = build
                .lines()
                .filter_map(|line| line.strip_prefix("DROP_GST_PLUGINS="))
                .collect();
            let [list] = lines.as_slice() else {
                panic!("build.sh sets DROP_GST_PLUGINS on one line: {lines:?}");
            };
            let dropped: Vec<&str> = list.trim_matches('"').split_whitespace().collect();
            let bundled: Vec<&str> = DENIED
                .into_iter()
                .filter(|name| !dropped.contains(name))
                .collect();
            assert!(
                bundled.is_empty(),
                "the AppImage would bundle {bundled:?}: DROP_GST_PLUGINS is {dropped:?}"
            );
        }
    }
}
