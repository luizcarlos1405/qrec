//! GPU safety (A§8.10, A§2.1).
//!
//! VA-API must never pick its own device: on the dev machine NVIDIA's
//! `renderD128` hangs anything that initializes it, including GStreamer's
//! plugin scan. So, before any thread starts, `main()` calls
//! [`prepare_gpu_env`], which
//!
//! 1. resolves the effective VA render node (project `recording.vaapiDevice`
//!    → config `encoder.vaapi_device` → the first Intel (`0x8086`) or AMD
//!    (`0x1002`) node; never NVIDIA automatically),
//! 2. sets `LIBVA_DRIVER_NAME` for that node ([`libva_driver_for`]): AMD's
//!    `radeonsi`; for Intel `i965` on the chips only it drives (older than
//!    Broadwell, and Cherry View/Braswell: [`intel_i965_only`]), else `iHD`
//!    where its file is installed, else `i965` where its is (the files
//!    libva would load, [`VaDrivers`]: a stat each, never opening a
//!    device), else `iHD`. It overrides an inherited value of another
//!    vendor, and leaves the variable alone only when an NVIDIA node is
//!    explicitly configured,
//! 3. when an NVIDIA device exists and isn't the chosen one, points
//!    `VK_DRIVER_FILES`/`VK_ICD_FILENAMES` at the chosen vendor's Vulkan
//!    driver (its manifest for this build's architecture:
//!    [`find_vulkan_icd`]) in every process (the window, the CLI, the
//!    headless host, and the probe children, which inherit it), and for the
//!    GUI `__EGL_VENDOR_LIBRARY_FILENAMES` at Mesa, unless the user set
//!    them; an inherited pin that already names that driver stays, noted;
//!    inside an AppImage EGL goes to the bundled Mesa whenever the chosen
//!    node is Intel's or AMD's. Both pins hold only while no NVIDIA card
//!    drives a screen ([`nvidia_display`]: one of its connectors reads
//!    `connected`, or it is the boot VGA device; sysfs attributes alone,
//!    [`drm_cards`], no device opened). While one does, no process pins EGL
//!    or Vulkan away from NVIDIA (noted): the pins keep NVIDIA's drivers off
//!    a GPU that may sleep or hang, like a laptop's offload GPU, while a
//!    card that drives a screen is awake and renders the desktop, which
//!    Mesa can't draw for. A status of `unknown`, or sysfs that can't be
//!    read, tells nothing, and the pins hold,
//! 4. for the GUI, sets `GDK_DISABLE=vulkan`, whichever GPU drives the
//!    screens, so GTK renders with GSK GL (GUI H-3), unless the user set
//!    `GDK_DISABLE` or `GSK_RENDERER`: Mesa's Vulkan loader opens every
//!    render node, NVIDIA's included, while it enumerates devices, even
//!    with the driver pinned. Inside an AppImage with no render node it may
//!    open, `GDK_DISABLE=gl,vulkan`: GTK draws with Cairo, since the bundled
//!    Mesa has no llvmpipe,
//! 5. keeps GStreamer's registry in Qrec's cache ([`plan_gst_env`]) and the
//!    GPU probers (nvcodec, qsv, msdk, hip, vaapi, vulkan) out of its plugin
//!    scan: each plugin folder that holds one is replaced in the plugin
//!    path by a copy of symlinks without them ([`crate::gst_plugins`]).
//!
//! Inside an AppImage (`$APPDIR` holds this executable: [`appimage_dir`])
//! the graphics manifests come from the bundle first (`$APPDIR/share`), and
//! an inherited `__EGL_VENDOR_LIBRARY_FILENAMES` or `VK_DRIVER_FILES` that
//! points into `$APPDIR` is the bundle's, not the user's: sharun sets the
//! Vulkan one in every start, a child Qrec starts included (the bundled
//! drivers, NVIDIA's host one added), and the EGL one, NVIDIA's vendor
//! first, when NVIDIA's kernel module is loaded. Qrec's rule then applies as
//! if they were unset (so while an NVIDIA card drives a screen sharun's
//! lists stay, NVIDIA's EGL first), but for one case: the Vulkan loader
//! reads `VK_DRIVER_FILES` instead of `VK_ICD_FILENAMES` when both are set,
//! so next to a `VK_ICD_FILENAMES` the user set, sharun's list gets the
//! user's value. A probe child exits before the rule runs, so inside an
//! AppImage its Vulkan list is sharun's again.
//!
//! The decision is pure ([`plan_gpu_env`]); applying it uses
//! `std::env::set_var`, which is only sound while the process has a single
//! thread (edition 2024 makes it `unsafe`). [`prepare_gpu_env`] checks
//! `/proc/self/task` and refuses to touch the environment once another
//! thread exists, so call it first thing in `main()`. The report is kept for
//! `qrec doctor` ([`startup_report`]), and the host's and the window's logs
//! print it once they are set up ([`log_startup_report`]). Each variable it
//! sets is first recorded as it was, raw bytes or unset ([`EnvRestore`],
//! [`startup_restores`]): the window gives those values back to the apps it
//! starts for the user and to a Qrec it starts as a new process, which
//! decides its own from the user's (A§8.10). After its first
//! frame the window logs how it draws, GL's strings read through the
//! libepoxy GTK loaded ([`current_gl_strings`]), and warns when that is
//! software GL on the Mesa EGL Qrec pinned ([`GpuReport::egl_pin`]).
//!
//! Probes that touch a render node run in a child process with a 10 s
//! deadline ([`run_probe_child`]): the child is the `qrec` binary itself,
//! whose `main()` starts with [`run_probe_if_requested`]. Today that is the
//! lookup of the H.264 encoders GStreamer records with
//! ([`Probe::H264Encoders`]): the VA ones bound to a node for
//! `VaapiCaps.gst_h264_factory` and `gst_h264_lp_factory`
//! ([`va_h264_factories_for`], by `device-path`, never by name), and
//! x264enc and openh264enc for `Capabilities.gst_h264`. One child loads the
//! host's driver ([`child_libva_driver`]), so GStreamer's registry, which
//! notes `LIBVA_DRIVER_NAME` for the VA plugin, stays the host's. No other
//! driver is tried: GStreamer's VA plugin registers no encoder with `i965`
//! (blocklisted unless `GST_VA_ALL_DRIVERS` is set), so on the chips only
//! `i965` drives, recordings are the CPU's. An NVIDIA node is never probed:
//! NVIDIA has no VA-API encoder.
//!
//! ffmpeg's `h264_vaapi` does encode with `i965`. A VA export loads the
//! driver its check passed with ([`export_libva_driver_for`]): the node's,
//! or Intel's other one where capability detection found only that one
//! encodes there (`capabilities.json` keeps it, [`VaDriverPick`]).
//!
//! ```ignore
//! fn main() {
//!     qrec_shell::gpu::run_probe_if_requested(); // exits when it is a probe child
//!     let args: Vec<_> = std::env::args_os().collect();
//!     let report = qrec_shell::gpu::prepare_gpu_env(&GpuInputs::discover(&args, is_gui));
//!     // … only now threads, GTK, GStreamer
//! }
//! ```

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use qrec_core::state::GstH264Caps;
use serde::{Deserialize, Serialize};

use crate::gst_plugins;

/// PCI vendor ids.
pub const VENDOR_INTEL: u16 = 0x8086;
pub const VENDOR_AMD: u16 = 0x1002;
pub const VENDOR_NVIDIA: u16 = 0x10de;
/// The virtual machines' GPUs: virtio-gpu (QEMU/KVM), VMware's SVGA and
/// QXL (Red Hat's QEMU devices).
pub const VENDOR_VIRTIO: u16 = 0x1af4;
pub const VENDOR_VMWARE: u16 = 0x15ad;
pub const VENDOR_QXL: u16 = 0x1b36;

/// Intel's libva drivers: intel-media-driver's (Broadwell and newer) and
/// intel-vaapi-driver's (older chips, and Cherry View and Braswell; it
/// drives Intel up to Comet Lake).
pub const DRIVER_IHD: &str = "iHD";
pub const DRIVER_I965: &str = "i965";
/// AMD's libva drivers (Mesa): `radeonsi`, and `r600` for cards older than
/// GCN, which Qrec keeps when it is inherited.
pub const DRIVER_RADEONSI: &str = "radeonsi";
pub const DRIVER_R600: &str = "r600";
/// The libva drivers Qrec loads or keeps, whose files [`VaDrivers`] looks
/// for.
pub const QREC_LIBVA_DRIVERS: [&str; 4] = [DRIVER_IHD, DRIVER_I965, DRIVER_RADEONSI, DRIVER_R600];

/// The variable libva reads to pick its driver.
pub const LIBVA_DRIVER_NAME: &str = "LIBVA_DRIVER_NAME";
/// glvnd's EGL vendor override.
pub const EGL_VENDOR_FILES: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
/// GTK features to turn off (GTK ≥ 4.16): Qrec's window disables `vulkan`.
pub const GDK_DISABLE: &str = "GDK_DISABLE";
/// GTK's renderer choice; set by the user, Qrec leaves GTK's renderer alone.
pub const GSK_RENDERER: &str = "GSK_RENDERER";
/// The Vulkan loader's driver list (current name).
pub const VK_DRIVER_FILES: &str = "VK_DRIVER_FILES";
/// The Vulkan loader's driver list (legacy name).
pub const VK_ICD_FILENAMES: &str = "VK_ICD_FILENAMES";

/// A DRM render node (`/dev/dri/renderD129`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderNode {
    pub path: String,
    /// PCI vendor id from sysfs; `None` when unreadable.
    pub vendor: Option<u16>,
    /// PCI device id from sysfs (`0x7d51`), which tells an Intel chip's
    /// generation; `None` when unreadable (a GPU that isn't on PCI).
    pub device_id: Option<u16>,
    /// Kernel driver (`i915`, `xe`, `amdgpu`, `nvidia`), from sysfs.
    pub driver: Option<String>,
}

/// `Intel`, `AMD`, `NVIDIA`, a virtual machine's GPU (`virtio-gpu`,
/// `VMware`, `QXL`) or the hex id.
pub fn vendor_name(vendor: u16) -> String {
    match vendor {
        VENDOR_INTEL => "Intel".into(),
        VENDOR_AMD => "AMD".into(),
        VENDOR_NVIDIA => "NVIDIA".into(),
        VENDOR_VIRTIO => "virtio-gpu".into(),
        VENDOR_VMWARE => "VMware".into(),
        VENDOR_QXL => "QXL".into(),
        other => format!("{other:#06x}"),
    }
}

/// Whether a vendor id is a virtual machine's GPU.
pub fn is_virtual_gpu(vendor: u16) -> bool {
    matches!(vendor, VENDOR_VIRTIO | VENDOR_VMWARE | VENDOR_QXL)
}

/// Whether only Intel's i965 driver drives an Intel GPU, by its PCI device
/// id: the chips older than Broadwell (G45 to Haswell, Bay Trail
/// included), where iHD starts, and the Broadwell-generation Atoms Cherry
/// View and Braswell, which iHD doesn't drive either (intel-vaapi-driver's
/// own lists of them).
pub fn intel_i965_only(device_id: u16) -> bool {
    // Haswell's ids: these low bytes under 0x04, 0x0a, 0x0c and 0x0d.
    const HASWELL: [u8; 15] = [
        0x02, 0x06, 0x0a, 0x0b, 0x0e, 0x12, 0x16, 0x1a, 0x1b, 0x1e, 0x22, 0x26, 0x2a, 0x2b, 0x2e,
    ];
    let [high, low] = device_id.to_be_bytes();
    match high {
        0x04 | 0x0a | 0x0c | 0x0d => HASWELL.contains(&low),
        _ => matches!(
            device_id,
            // G45/G43/G41, GM45, Q45/Q43, B43.
            0x2a42 | 0x2e02 | 0x2e12 | 0x2e22 | 0x2e32 | 0x2e42 | 0x2e92
            // Ironlake.
            | 0x0042 | 0x0046
            // Sandy Bridge.
            | 0x0102 | 0x0106 | 0x010a | 0x0112 | 0x0116 | 0x0122 | 0x0126
            // Ivy Bridge.
            | 0x0152 | 0x0156 | 0x015a | 0x0162 | 0x0166 | 0x016a
            // Bay Trail.
            | 0x0f31 | 0x0f32 | 0x0f33 | 0x0155 | 0x0157
            // Cherry View and Braswell.
            | 0x22b0 | 0x22b1 | 0x22b2 | 0x22b3
        ),
    }
}

/// The libva driver a node of `vendor` (and PCI `device_id`) loads, from
/// the driver files `drivers` found (A§8.10): for Intel `i965` on the chips
/// only it drives ([`intel_i965_only`]), else `iHD` where its file is, else
/// `i965` where its is, else `iHD`; for AMD `radeonsi`. `None` for any
/// other vendor: NVIDIA has no VA-API encoder, and a virtual machine's GPU
/// isn't one Qrec picks.
pub fn libva_driver_for(
    vendor: u16,
    device_id: Option<u16>,
    drivers: &VaDrivers,
) -> Option<&'static str> {
    match vendor {
        VENDOR_INTEL if device_id.is_some_and(intel_i965_only) => Some(DRIVER_I965),
        VENDOR_INTEL if !drivers.has(DRIVER_IHD) && drivers.has(DRIVER_I965) => Some(DRIVER_I965),
        VENDOR_INTEL => Some(DRIVER_IHD),
        VENDOR_AMD => Some(DRIVER_RADEONSI),
        _ => None,
    }
}

/// Intel's other libva driver: `i965` for `iHD` and back.
pub fn other_intel_driver(driver: &str) -> Option<&'static str> {
    match driver {
        DRIVER_IHD => Some(DRIVER_I965),
        DRIVER_I965 => Some(DRIVER_IHD),
        _ => None,
    }
}

/// The driver to run ffmpeg's h264_vaapi check with again where it failed
/// with `failed` on `node` (`caps::detect`, `qrec doctor`): on an Intel
/// node, Intel's other driver when its file is installed and it drives the
/// chip (`iHD` doesn't drive those only `i965` does). Never on another
/// vendor. Only ffmpeg's check: GStreamer's VA plugin registers no encoder
/// with `i965`, so its probe is never run again.
pub fn retry_driver(node: &RenderNode, failed: &str, drivers: &VaDrivers) -> Option<&'static str> {
    if node.vendor != Some(VENDOR_INTEL) {
        return None;
    }
    let i965_only = node.device_id.is_some_and(intel_i965_only);
    other_intel_driver(failed)
        .filter(|other| drivers.has(other))
        .filter(|other| !(*other == DRIVER_IHD && i965_only))
}

/// Whether an inherited `LIBVA_DRIVER_NAME` already fits the vendor (the
/// legacy drivers count: `i965` for old Intel, `r600` for old AMD).
pub fn driver_fits_vendor(driver: &str, vendor: u16) -> bool {
    match vendor {
        VENDOR_INTEL => matches!(driver, DRIVER_IHD | DRIVER_I965),
        VENDOR_AMD => matches!(driver, DRIVER_RADEONSI | DRIVER_R600),
        _ => false,
    }
}

/// The libva driver files Qrec's drivers ([`QREC_LIBVA_DRIVERS`]) have on
/// this machine: `<name>_drv_video.so` in the directories libva loads them
/// from. Found with a stat each: no driver, and no device, is opened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VaDrivers {
    /// The directories libva looks in: `LIBVA_DRIVERS_PATH`'s when it is
    /// set (libva then looks nowhere else), else the standard ones that
    /// exist ([`standard_libva_dirs`]).
    pub dirs: Vec<PathBuf>,
    /// Each driver found, by name (`iHD`), with its file: the first
    /// directory's that has one.
    pub found: BTreeMap<String, PathBuf>,
}

impl VaDrivers {
    /// Looks in `LIBVA_DRIVERS_PATH`'s directories (`libva_drivers_path`,
    /// colon-separated, absolute ones only), else in the standard ones.
    pub fn new(libva_drivers_path: Option<&str>) -> Self {
        let dirs = match libva_drivers_path.filter(|p| !p.trim().is_empty()) {
            Some(path) => path
                .split(':')
                .filter(|d| d.starts_with('/'))
                .map(PathBuf::from)
                .collect(),
            None => standard_libva_dirs()
                .into_iter()
                .filter(|d| d.is_dir())
                .collect(),
        };
        Self::scan(dirs)
    }

    /// This process's (`LIBVA_DRIVERS_PATH`).
    pub fn from_process() -> Self {
        Self::new(std::env::var("LIBVA_DRIVERS_PATH").ok().as_deref())
    }

    /// Qrec's driver files in `dirs`.
    pub fn scan(mut dirs: Vec<PathBuf>) -> Self {
        dirs.dedup();
        let found = QREC_LIBVA_DRIVERS
            .iter()
            .filter_map(|name| {
                dirs.iter()
                    .map(|dir| dir.join(format!("{name}_drv_video.so")))
                    .find(|file| file.is_file())
                    .map(|file| ((*name).to_owned(), file))
            })
            .collect();
        Self { dirs, found }
    }

    /// The file of the driver `name`, when it is installed.
    pub fn file(&self, name: &str) -> Option<&Path> {
        self.found.get(name).map(PathBuf::as_path)
    }

    pub fn has(&self, name: &str) -> bool {
        self.found.contains_key(name)
    }
}

/// Where distributions install libva's drivers, in libva's own order where
/// it searches several: NixOS's `/run/opengl-driver/lib/dri`; Fedora's
/// RPM Fusion directories (`dri-nonfree`, `dri-freeworld`), then
/// `/usr/lib64/dri` (Fedora, openSUSE); Debian's and Ubuntu's
/// `/usr/lib/<arch>-linux-gnu/dri`; `/usr/lib/dri` (Arch, Alpine, Void);
/// Gentoo's `va/drivers`; and `/usr/local/lib/dri` (built from source).
pub fn standard_libva_dirs() -> Vec<PathBuf> {
    [
        "/run/opengl-driver/lib/dri".to_owned(),
        "/usr/lib64/dri-nonfree".to_owned(),
        "/usr/lib64/dri-freeworld".to_owned(),
        "/usr/lib64/dri".to_owned(),
        format!("/usr/lib/{}-linux-gnu/dri", std::env::consts::ARCH),
        "/usr/lib/dri".to_owned(),
        "/usr/lib64/va/drivers".to_owned(),
        "/usr/lib/va/drivers".to_owned(),
        "/usr/local/lib/dri".to_owned(),
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

/// The libva driver VA exports load on a node where ffmpeg's h264_vaapi
/// check failed with the node's own ([`child_libva_driver`]) and passed
/// with Intel's other one ([`retry_driver`]): `capabilities.json`'s
/// `exportDriver`, written by `caps::detect`. [`export_libva_driver`] uses
/// it while the node and its PCI device id are the same and its file is
/// installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaDriverPick {
    /// The render node (`/dev/dri/renderD128`), as sysfs lists it.
    pub device: String,
    /// Its PCI device id when it was checked.
    pub device_id: Option<u16>,
    /// `i965` or `iHD`.
    pub driver: String,
}

impl VaDriverPick {
    /// It was made for `node`, the same GPU.
    pub fn is_for(&self, node: &RenderNode) -> bool {
        self.device == node.path && self.device_id == node.device_id
    }
}

/// The `LIBVA_DRIVER_NAME` a child process that opens `node` gets (a GPU
/// probe, the h264_vaapi check): `inherited`, this process's, when it fits
/// the node's vendor (`main()` pinned it: [`plan_gpu_env`]), else the
/// node's ([`libva_driver_for`]). `None` for NVIDIA and other vendors: the
/// child keeps the inherited value.
pub fn child_libva_driver(
    node: &RenderNode,
    inherited: Option<&str>,
    drivers: &VaDrivers,
) -> Option<String> {
    let vendor = node.vendor?;
    match inherited {
        Some(driver) if driver_fits_vendor(driver, vendor) => Some(driver.to_owned()),
        _ => libva_driver_for(vendor, node.device_id, drivers).map(str::to_owned),
    }
}

/// The `LIBVA_DRIVER_NAME` of a VA export on `node`: the one its h264_vaapi
/// check passed with. That is the node's ([`child_libva_driver`]), unless
/// capability detection found only Intel's other driver encodes there
/// (`pick`): then that one, while the pick is for this node and GPU, fits
/// its vendor and its file is installed. `None` for NVIDIA and other
/// vendors.
pub fn export_libva_driver(
    node: &RenderNode,
    inherited: Option<&str>,
    drivers: &VaDrivers,
    pick: Option<&VaDriverPick>,
) -> Option<String> {
    let vendor = node.vendor?;
    match pick {
        Some(pick)
            if pick.is_for(node)
                && driver_fits_vendor(&pick.driver, vendor)
                && drivers.has(&pick.driver) =>
        {
            Some(pick.driver.clone())
        }
        _ => child_libva_driver(node, inherited, drivers),
    }
}

/// [`export_libva_driver`] for a device path on this machine: its render
/// node from sysfs, this process's `LIBVA_DRIVER_NAME`, libva's driver
/// files and the pick in Qrec's capabilities cache (read now: the session's
/// detection wrote it before any export). `None` when the path is no
/// render node of a known vendor.
pub fn export_libva_driver_for(device: &str) -> Option<String> {
    let nodes = render_nodes();
    let node = node_for(device, &nodes)?;
    let inherited = std::env::var(LIBVA_DRIVER_NAME).ok();
    let pick = crate::paths::UserDirs::resolve(&crate::paths::Env::from_process())
        .ok()
        .and_then(|dirs| crate::caps::read_export_driver(&dirs.capabilities_cache()));
    export_libva_driver(
        node,
        inherited.as_deref(),
        &VaDrivers::from_process(),
        pick.as_ref(),
    )
}

/// The render nodes listed in `sys_class_drm` (`/sys/class/drm`), as paths
/// under `dev_dri` (`/dev/dri`), sorted by node number. Never opens a device.
pub fn scan_render_nodes(sys_class_drm: &Path, dev_dri: &Path) -> Vec<RenderNode> {
    let Ok(entries) = fs::read_dir(sys_class_drm) else {
        return Vec::new();
    };
    let mut nodes: Vec<(u32, RenderNode)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let number: u32 = name.strip_prefix("renderD")?.parse().ok()?;
            let device = entry.path().join("device");
            let hex = |file: &str| {
                fs::read_to_string(device.join(file))
                    .ok()
                    .and_then(|text| parse_hex_u16(text.trim()))
            };
            let driver = fs::read_link(device.join("driver"))
                .ok()
                .and_then(|link| link.file_name().map(|n| n.to_string_lossy().into_owned()));
            let path = dev_dri.join(&name).to_string_lossy().into_owned();
            Some((
                number,
                RenderNode {
                    path,
                    vendor: hex("vendor"),
                    device_id: hex("device"),
                    driver,
                },
            ))
        })
        .collect();
    nodes.sort_by_key(|(number, _)| *number);
    nodes.into_iter().map(|(_, node)| node).collect()
}

/// The machine's render nodes (`/sys/class/drm/renderD*`).
pub fn render_nodes() -> Vec<RenderNode> {
    scan_render_nodes(Path::new("/sys/class/drm"), Path::new("/dev/dri"))
}

/// A DRM card listed in `/sys/class/drm` (`card1`), with what tells whether
/// it drives a screen ([`nvidia_display`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrmCard {
    /// `card1`.
    pub name: String,
    /// The PCI vendor id of its device (the PCI device its render node
    /// shares); `None` when unreadable or not on PCI.
    pub vendor: Option<u16>,
    /// `device/boot_vga`: whether it is the firmware's display device, the
    /// one the computer booted on. Only VGA-class PCI devices have the file
    /// (a laptop's NVIDIA 3D controller doesn't): `None` without it, or
    /// when it can't be read.
    pub boot_vga: Option<bool>,
    /// Its connectors whose `status` reads `connected` (`eDP-1`), sorted.
    pub connected: Vec<String>,
}

/// The DRM cards listed in `sys_class_drm` (`/sys/class/drm`), sorted by
/// card number. Reads `cardN/device/vendor`, `cardN/device/boot_vga` and
/// each `cardN-<connector>/status`, attributes the kernel keeps: a
/// connector's status is what its last probe found, read without probing
/// again. Never opens or wakes a device.
pub fn scan_cards(sys_class_drm: &Path) -> Vec<DrmCard> {
    let Ok(entries) = fs::read_dir(sys_class_drm) else {
        return Vec::new();
    };
    let names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    let mut cards: Vec<(u32, DrmCard)> = names
        .iter()
        .filter_map(|name| {
            // `card1`, not its connector `card1-eDP-1`.
            let number: u32 = name.strip_prefix("card")?.parse().ok()?;
            let device = sys_class_drm.join(name).join("device");
            let read = |file: &str| fs::read_to_string(device.join(file)).ok();
            let boot_vga = read("boot_vga").and_then(|text| match text.trim() {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            });
            // `card1-` keeps `card10-DP-1` out of `card1`'s connectors.
            let prefix = format!("{name}-");
            let mut connected: Vec<String> = names
                .iter()
                .filter_map(|entry| {
                    let connector = entry.strip_prefix(&prefix)?;
                    let status =
                        fs::read_to_string(sys_class_drm.join(entry).join("status")).ok()?;
                    (status.trim() == "connected").then(|| connector.to_owned())
                })
                .collect();
            connected.sort();
            Some((
                number,
                DrmCard {
                    name: name.clone(),
                    vendor: read("vendor").and_then(|text| parse_hex_u16(text.trim())),
                    boot_vga,
                    connected,
                },
            ))
        })
        .collect();
    cards.sort_by_key(|(number, _)| *number);
    cards.into_iter().map(|(_, card)| card).collect()
}

/// The machine's DRM cards (`/sys/class/drm/card*`).
pub fn drm_cards() -> Vec<DrmCard> {
    scan_cards(Path::new("/sys/class/drm"))
}

/// Why an NVIDIA card drives a screen, if one does: one of its connectors
/// is connected ("card0: DP-1 connected"), or it is the boot VGA device
/// ("card0 is the boot VGA device"), since nvidia-drm without modesetting
/// lists no connectors while NVIDIA's X driver drives the screens, and a
/// desktop's compositor or X server renders on its boot GPU. `None` when
/// none does or sysfs doesn't tell (a status of `unknown`, attributes that
/// can't be read): then Qrec keeps its pins away from NVIDIA (A§8.10).
pub fn nvidia_display(cards: &[DrmCard]) -> Option<String> {
    cards
        .iter()
        .filter(|card| card.vendor == Some(VENDOR_NVIDIA))
        .find_map(|card| {
            if !card.connected.is_empty() {
                Some(format!(
                    "{}: {} connected",
                    card.name,
                    card.connected.join(", ")
                ))
            } else if card.boot_vga == Some(true) {
                Some(format!("{} is the boot VGA device", card.name))
            } else {
                None
            }
        })
}

/// Whether this process may open a render node's device file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeAccess {
    pub path: String,
    /// Why it can't ("No such file or directory (os error 2)": sysfs lists
    /// the GPU, but a container didn't get its device); `None` when it can.
    pub error: Option<String>,
}

/// [`NodeAccess`] for each node, by access(2) for reading and writing: a
/// permission check, so no device is opened, NVIDIA's included (A§8.10).
pub fn node_access(nodes: &[RenderNode]) -> Vec<NodeAccess> {
    nodes
        .iter()
        .map(|node| NodeAccess {
            path: node.path.clone(),
            error: may_open(Path::new(&node.path)).err().map(|e| e.to_string()),
        })
        .collect()
}

/// access(2) with `R_OK | W_OK`.
fn may_open(path: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: access(2) reads a NUL-terminated path that outlives the call;
    // it opens nothing.
    if unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn parse_hex_u16(text: &str) -> Option<u16> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u16::from_str_radix(digits, 16).ok()
}

/// Where the effective VA device came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceOrigin {
    /// The project's `recording.vaapiDevice`.
    Project,
    /// The user config's `encoder.vaapi_device`.
    Config,
    /// The first Intel or AMD render node.
    Auto,
}

/// The effective VA render node (A§2.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaChoice {
    /// The node as configured or found (`/dev/dri/renderD129`).
    pub device: String,
    /// Its PCI vendor, when the node is known.
    pub vendor: Option<u16>,
    pub origin: DeviceOrigin,
}

/// Resolves the effective VA render node: the project's device, else the
/// config's, else the first Intel or AMD node. NVIDIA is used only when
/// configured explicitly; `None` = no usable node.
pub fn effective_va_device(
    project: Option<&str>,
    config: Option<&str>,
    nodes: &[RenderNode],
) -> Option<VaChoice> {
    let configured = |device: &str, origin| VaChoice {
        device: device.to_owned(),
        vendor: node_for(device, nodes).and_then(|n| n.vendor),
        origin,
    };
    fn non_empty(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|s| !s.is_empty())
    }
    if let Some(device) = non_empty(project) {
        return Some(configured(device, DeviceOrigin::Project));
    }
    if let Some(device) = non_empty(config) {
        return Some(configured(device, DeviceOrigin::Config));
    }
    nodes
        .iter()
        .find(|n| matches!(n.vendor, Some(VENDOR_INTEL | VENDOR_AMD)))
        .map(|n| VaChoice {
            device: n.path.clone(),
            vendor: n.vendor,
            origin: DeviceOrigin::Auto,
        })
}

/// The node a configured path refers to: the same path, or the same file
/// after resolving symlinks (`/dev/dri/by-path/…-render`).
pub fn node_for<'a>(device: &str, nodes: &'a [RenderNode]) -> Option<&'a RenderNode> {
    if let Some(node) = nodes.iter().find(|n| n.path == device) {
        return Some(node);
    }
    let canonical = fs::canonicalize(device).ok()?;
    nodes
        .iter()
        .find(|n| fs::canonicalize(&n.path).ok().as_deref() == Some(canonical.as_path()))
}

/// One environment variable to set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvChange {
    pub key: String,
    pub value: String,
    /// The inherited value it replaces.
    pub previous: Option<String>,
}

/// A variable this process's startup set, as it was before (A§8.10): what
/// a program Qrec starts for the user gets back ([`startup_restores`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvRestore {
    pub key: String,
    /// Its value before; `None` when it wasn't set. Raw bytes, so an empty
    /// or non-UTF-8 value comes back as it was ([`EnvChange::previous`]
    /// drops both).
    pub original: Option<OsString>,
}

/// What undoes `changes`: each key they set, once, in their order, with
/// its value in the environment as it was before them (`before`).
pub fn env_restores(
    changes: &[EnvChange],
    before: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<EnvRestore> {
    let mut restores: Vec<EnvRestore> = Vec::new();
    for change in changes {
        if !restores.iter().any(|r| r.key == change.key) {
            restores.push(EnvRestore {
                key: change.key.clone(),
                original: before(&change.key),
            });
        }
    }
    restores
}

/// `command` gets the values `restores` give back: each variable set to
/// its original, or removed when it had none (Qrec starting Qrec as a new
/// process, which decides its own variables from the user's).
pub fn restore_startup_env(command: &mut std::process::Command, restores: &[EnvRestore]) {
    for restore in restores {
        match &restore.original {
            Some(value) => {
                command.env(&restore.key, value);
            }
            None => {
                command.env_remove(&restore.key);
            }
        }
    }
}

/// What [`plan_gpu_env`] decided.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuEnvPlan {
    pub changes: Vec<EnvChange>,
    /// Human notes for logs and `doctor` (overrides, skipped steps).
    pub notes: Vec<String>,
}

/// The inputs of [`plan_gpu_env`], gathered by the caller.
pub struct GpuEnvInputs<'a> {
    pub choice: Option<&'a VaChoice>,
    pub nodes: &'a [RenderNode],
    /// The window renders with EGL and GTK's renderer: those pins are its
    /// own. Vulkan is pinned for every process.
    pub for_gui: bool,
    /// Reads an inherited environment variable.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// Mesa's glvnd EGL vendor file, if found.
    pub mesa_egl_vendor: Option<String>,
    /// The chosen vendor's Vulkan driver manifest for this build's
    /// architecture ([`find_vulkan_icd`]), if found.
    pub vulkan_icd: Option<String>,
    /// The libva driver the chosen node needs ([`libva_driver_for`]: its
    /// vendor and generation, and the driver files).
    pub va_driver: Option<&'a str>,
    /// The AppImage's folder when Qrec runs from one ([`appimage_dir`]).
    pub appdir: Option<&'a str>,
    /// Whether this process may open each of `nodes` ([`node_access`]).
    pub access: &'a [NodeAccess],
    /// The DRM cards ([`drm_cards`]): while an NVIDIA card drives a screen
    /// ([`nvidia_display`]), nothing is pinned away from NVIDIA.
    pub cards: &'a [DrmCard],
}

/// The GUI's `GDK_DISABLE`: Vulkan off (GSK GL), and GL too (Cairo).
const GDK_DISABLE_VULKAN: &str = "vulkan";
const GDK_DISABLE_GL_VULKAN: &str = "gl,vulkan";

/// Decides which variables to set (pure; A§8.10).
pub fn plan_gpu_env(inputs: &GpuEnvInputs<'_>) -> GpuEnvPlan {
    let mut plan = GpuEnvPlan::default();
    let inherited = |key: &str| (inputs.env)(key).filter(|v| !v.is_empty());
    // Inside an AppImage a value that points into it is the bundle's
    // (sharun's), which Qrec's rule replaces; any other is the user's.
    let bundles = |value: &str| {
        inputs.appdir.is_some_and(|dir| {
            value
                .split(':')
                .any(|entry| Path::new(entry).starts_with(dir))
        })
    };
    let users = |key: &str| inherited(key).filter(|value| !bundles(value));
    match inputs.choice {
        None => plan.notes.push(
            "no Intel or AMD render node: VA-API stays off, LIBVA_DRIVER_NAME untouched".into(),
        ),
        Some(choice) => match choice.vendor {
            None => plan.notes.push(format!(
                "can't read the PCI vendor of {}; LIBVA_DRIVER_NAME untouched",
                choice.device
            )),
            Some(VENDOR_NVIDIA) => plan.notes.push(format!(
                "{} is an NVIDIA node and was configured explicitly; LIBVA_DRIVER_NAME untouched",
                choice.device
            )),
            Some(vendor) => match inputs.va_driver {
                None => plan.notes.push(format!(
                    "no known libva driver for vendor {} ({}); LIBVA_DRIVER_NAME untouched",
                    vendor_name(vendor),
                    choice.device
                )),
                Some(driver) => {
                    let previous = inherited(LIBVA_DRIVER_NAME);
                    // An inherited value stays when it is right, or the same
                    // vendor's other driver (set by the user).
                    if !previous
                        .as_deref()
                        .is_some_and(|p| driver_fits_vendor(p, vendor))
                    {
                        if let Some(previous) = &previous {
                            plan.notes.push(format!(
                                "overriding inherited LIBVA_DRIVER_NAME={previous}: {} is {}, so \
                                 {driver}",
                                choice.device,
                                vendor_name(vendor)
                            ));
                        }
                        plan.changes.push(EnvChange {
                            key: LIBVA_DRIVER_NAME.into(),
                            value: driver.into(),
                            previous,
                        });
                    }
                }
            },
        },
    }

    let nvidia_present = inputs.nodes.iter().any(|n| n.vendor == Some(VENDOR_NVIDIA));
    let chosen_vendor = inputs.choice.and_then(|c| c.vendor);
    let intel_or_amd = matches!(chosen_vendor, Some(VENDOR_INTEL | VENDOR_AMD));
    // EGL is the window's: the CLI and the hosts draw nothing.
    let on_intel_or_amd = inputs.for_gui && intel_or_amd;
    // The pins below keep NVIDIA's drivers off a GPU that may sleep or hang
    // (a laptop's offload GPU). A card that drives a screen is awake and
    // renders the desktop, which Mesa can't draw for: while one does, no
    // process pins EGL or Vulkan away from NVIDIA. Only sysfs tells, and
    // no evidence (unreadable, a status of `unknown`) keeps the pins.
    let nvidia_screen = nvidia_display(inputs.cards);
    // What isn't pinned for that reason, said once below.
    let mut not_pinned: Vec<&str> = Vec::new();
    // EGL away from NVIDIA's driver; inside an AppImage always to the
    // bundled Mesa, so neither NVIDIA's EGL nor the host's Mesa (NixOS's
    // /run/opengl-driver) loads among the bundled libraries.
    if on_intel_or_amd && (nvidia_present || inputs.appdir.is_some()) {
        let previous = inherited(EGL_VENDOR_FILES);
        if users(EGL_VENDOR_FILES).is_some() {
            plan.notes
                .push(format!("{EGL_VENDOR_FILES} is set by the user; left alone"));
        } else if nvidia_screen.is_some() {
            // glvnd tries NVIDIA's EGL first, which takes a display on
            // NVIDIA, then Mesa's. Inside an AppImage sharun's list stays:
            // the host's NVIDIA EGL first, then the bundled Mesa.
            not_pinned.push("EGL");
        } else if let Some(file) = &inputs.mesa_egl_vendor {
            if previous.is_some() {
                plan.notes.push(format!(
                    "{EGL_VENDOR_FILES} came with the AppImage, not from the user: Qrec \
                     pins the bundled Mesa"
                ));
            }
            plan.changes.push(EnvChange {
                key: EGL_VENDOR_FILES.into(),
                value: file.clone(),
                previous,
            });
        } else {
            plan.notes
                .push("Mesa's EGL vendor file wasn't found; EGL may pick the NVIDIA driver".into());
        }
    }
    // Vulkan away from NVIDIA's driver in every process (the window, the
    // CLI, the headless host; the probe children inherit it, outside an
    // AppImage): one driver list wherever Vulkan loads. A pin that already
    // names the chosen driver (the CLI's, which the headless host it starts
    // inherits) stays, noted as such rather than as the user's, and so do
    // the user's values, NVIDIA driving a screen or not. GStreamer's Vulkan
    // plugin, whose registry entry notes these variables, is out of the
    // plugin scan (gst_plugins).
    if intel_or_amd && nvidia_present {
        let pinned = inputs.vulkan_icd.as_deref().filter(|file| {
            [VK_DRIVER_FILES, VK_ICD_FILENAMES]
                .into_iter()
                .all(|key| inherited(key).as_deref() == Some(*file))
        });
        match (pinned, users(VK_DRIVER_FILES), users(VK_ICD_FILENAMES)) {
            (Some(file), ..) => plan.notes.push(format!(
                "{VK_DRIVER_FILES} and {VK_ICD_FILENAMES} already name the chosen GPU's Vulkan \
                 driver ({file})"
            )),
            // Inside an AppImage the Vulkan loader would read sharun's
            // VK_DRIVER_FILES and ignore the user's VK_ICD_FILENAMES (the
            // newer variable wins when both are set): the user's list goes
            // into the one the loader reads.
            (None, None, Some(icds)) if inherited(VK_DRIVER_FILES).is_some() => {
                plan.notes.push(format!(
                    "{VK_ICD_FILENAMES} is set by the user, and {VK_DRIVER_FILES}, which the \
                     Vulkan loader reads instead of it, came with the AppImage: Qrec gives \
                     {VK_DRIVER_FILES} the user's value"
                ));
                plan.changes.push(EnvChange {
                    key: VK_DRIVER_FILES.into(),
                    value: icds,
                    previous: inherited(VK_DRIVER_FILES),
                });
            }
            (None, Some(_), Some(_)) => plan.notes.push(format!(
                "{VK_DRIVER_FILES} and {VK_ICD_FILENAMES} are set by the user; left alone"
            )),
            (None, Some(_), None) => plan
                .notes
                .push(format!("{VK_DRIVER_FILES} is set by the user; left alone")),
            (None, None, Some(_)) => plan
                .notes
                .push(format!("{VK_ICD_FILENAMES} is set by the user; left alone")),
            // The loader's own list, NVIDIA's driver included (inside an
            // AppImage sharun's: the bundled drivers and the host's NVIDIA
            // one).
            (None, None, None) if nvidia_screen.is_some() => not_pinned.push("Vulkan"),
            (None, None, None) => match &inputs.vulkan_icd {
                Some(file) => {
                    for key in [VK_DRIVER_FILES, VK_ICD_FILENAMES] {
                        plan.changes.push(EnvChange {
                            key: key.into(),
                            value: file.clone(),
                            previous: inherited(key),
                        });
                    }
                }
                None => plan.notes.push(
                    "the chosen GPU's Vulkan driver manifest wasn't found; Vulkan may pick the \
                     NVIDIA driver"
                        .into(),
                ),
            },
        }
    }
    if let Some(why) = &nvidia_screen
        && !not_pinned.is_empty()
    {
        let verb = if not_pinned.len() == 1 {
            "isn't"
        } else {
            "aren't"
        };
        plan.notes.push(format!(
            "NVIDIA drives a screen ({why}): {} {verb} pinned away from it",
            not_pinned.join(" and ")
        ));
    }

    // GUI H-3: GSK GL, never Vulkan (which opens every render node while it
    // enumerates devices), unless the user chose GTK's renderer. Their
    // choice is noted for every command, so `qrec doctor` shows it. Inside
    // an AppImage with no render node to open, Cairo: the bundled Mesa has
    // no llvmpipe, and GL on its softpipe is slow.
    let no_node = inputs.access.iter().all(|node| node.error.is_some());
    let cairo = inputs.for_gui && inputs.appdir.is_some() && no_node;
    let disable = if cairo {
        GDK_DISABLE_GL_VULKAN
    } else {
        GDK_DISABLE_VULKAN
    };
    let chosen: Vec<String> = [GDK_DISABLE, GSK_RENDERER]
        .into_iter()
        .filter_map(|key| inherited(key).map(|value| format!("{key}={value}")))
        .collect();
    if !chosen.is_empty() {
        plan.notes.push(format!(
            "{} set by the user: the Qrec window renders as it says (Qrec would set {GDK_DISABLE}={disable})",
            chosen.join(" and ")
        ));
    } else if inputs.for_gui {
        if cairo {
            plan.notes.push(format!(
                "{}: the window draws with Cairo ({GDK_DISABLE}={disable}), since the \
                 AppImage's Mesa has no llvmpipe and its softpipe is slow",
                no_render_node(inputs.access)
            ));
        }
        plan.changes.push(EnvChange {
            key: GDK_DISABLE.into(),
            value: disable.into(),
            previous: None,
        });
    }
    plan
}

/// Why no render node draws: there is none, or each one's access error.
fn no_render_node(access: &[NodeAccess]) -> String {
    if access.is_empty() {
        return "no GPU render node".to_owned();
    }
    let why: Vec<String> = access
        .iter()
        .map(|node| format!("{}: {}", node.path, node.error.as_deref().unwrap_or("?")))
        .collect();
    format!("no render node can be opened ({})", why.join("; "))
}

/// GStreamer's registry file ([`plan_gst_env`]).
pub const GST_REGISTRY: &str = "GST_REGISTRY_1_0";

/// Search paths of gst-plugins-bad's `lv2`, `ladspa` and `frei0r`
/// elements. Qrec uses none of these effects.
pub const EFFECT_PLUGIN_PATHS: [&str; 3] = ["LV2_PATH", "LADSPA_PATH", "FREI0R_PATH"];

/// Step 5: GStreamer's plugin scan stays Qrec's own. The registry is Qrec's
/// cache file (`$XDG_CACHE_HOME/qrec/gstreamer-registry-<arch>.bin`) unless
/// the user names one, so other GStreamer apps never make it stale and the
/// scan, which opens every render node through the `va` plugin, runs only
/// when Qrec's plugins change. The LV2, LADSPA and frei0r search paths are
/// emptied, so the scan never loads the user's effect plugins (and their
/// warnings) into the recorder. The GPU probers stay out of the scan too
/// ([`crate::gst_plugins`]).
pub fn plan_gst_env(env: &dyn Fn(&str) -> Option<String>) -> GpuEnvPlan {
    let mut plan = GpuEnvPlan::default();
    let inherited = |key: &str| env(key).filter(|v| !v.is_empty());
    if inherited(GST_REGISTRY).is_none() {
        match qrec_cache_dir(env) {
            Some(dir) => plan.changes.push(EnvChange {
                key: GST_REGISTRY.into(),
                value: format!("{dir}/gstreamer-registry-{}.bin", std::env::consts::ARCH),
                previous: None,
            }),
            None => plan.notes.push(
                "neither XDG_CACHE_HOME nor HOME is set: GStreamer keeps its shared registry"
                    .into(),
            ),
        }
    }
    for key in EFFECT_PLUGIN_PATHS {
        if env(key).as_deref() != Some("") {
            plan.changes.push(EnvChange {
                key: key.into(),
                value: String::new(),
                previous: inherited(key),
            });
        }
    }
    plan
}

/// `<cache>/qrec` as text: `$XDG_CACHE_HOME/qrec`, else `$HOME/.cache/qrec`
/// (empty values count as unset). It holds GStreamer's registry
/// ([`plan_gst_env`]) and the copies of its plugin folders
/// ([`crate::gst_plugins`]); `None` without either variable.
pub(crate) fn qrec_cache_dir(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let inherited = |key: &str| env(key).filter(|v| !v.is_empty());
    let cache = inherited("XDG_CACHE_HOME")
        .or_else(|| inherited("HOME").map(|home| format!("{home}/.cache")))?;
    Some(format!("{cache}/qrec"))
}

/// Directories holding `glvnd/` and `vulkan/` data, in the order they are
/// searched: the AppImage's own (`$APPDIR/share`) when Qrec runs from one,
/// NixOS's driver dir, `$XDG_DATA_DIRS` (default
/// `/usr/local/share:/usr/share`) and `/etc`, each once. Inside an AppImage
/// the bundle's manifests win: NixOS's names its Mesa by a store path, a
/// host library among the bundled ones.
pub fn graphics_data_dirs(xdg_data_dirs: Option<&str>, appdir: Option<&str>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = appdir
        .map(|dir| Path::new(dir).join("share"))
        .into_iter()
        .collect();
    dirs.push(PathBuf::from("/run/opengl-driver/share"));
    let xdg = xdg_data_dirs
        .filter(|s| !s.is_empty())
        .unwrap_or("/usr/local/share:/usr/share");
    dirs.extend(
        xdg.split(':')
            .filter(|d| d.starts_with('/'))
            .map(PathBuf::from),
    );
    dirs.push(PathBuf::from("/etc"));
    let mut seen = std::collections::BTreeSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

/// `<dir>/glvnd/egl_vendor.d/*mesa*.json` in the first dir that has one.
pub fn find_mesa_egl_vendor(data_dirs: &[PathBuf]) -> Option<String> {
    data_dirs.iter().find_map(|dir| {
        json_files(&dir.join("glvnd/egl_vendor.d"))
            .into_iter()
            .find(|name| name.to_ascii_lowercase().contains("mesa"))
            .map(|name| {
                dir.join("glvnd/egl_vendor.d")
                    .join(name)
                    .to_string_lossy()
                    .into_owned()
            })
    })
}

/// The chosen vendor's Vulkan driver manifest for a process of `arch`
/// (`std::env::consts::ARCH`; its `x86` is i386 to i686):
/// `<dir>/vulkan/icd.d/intel_icd…` (in any dir before `intel_hasvk_icd…`)
/// or `radeon_icd…`, in the first dir holding one that fits, the first by
/// name there. Mesa's per-architecture name, `<prefix>.<cpu>.json`, fits by
/// its cpu: Fedora installs `intel_icd.i686.json` next to
/// `intel_icd.x86_64.json`, and the 32-bit one sorts first. A neutral
/// `<prefix>.json` fits by its `ICD.library_arch`, else by its
/// `ICD.library_path`: a bare name fits (the Vulkan loader finds it on this
/// process's own library path), a path must be an ELF library of `arch`
/// (its header's class and machine). A manifest or library that can't be
/// read or told apart fits, as before. Other names never do
/// (`intel_icd_debug.json`).
pub fn find_vulkan_icd(data_dirs: &[PathBuf], vendor: u16, arch: &str) -> Option<String> {
    let prefixes: &[&str] = match vendor {
        VENDOR_INTEL => &["intel_icd", "intel_hasvk_icd"],
        VENDOR_AMD => &["radeon_icd"],
        _ => return None,
    };
    prefixes.iter().find_map(|prefix| {
        data_dirs.iter().find_map(|dir| {
            let icd_dir = dir.join("vulkan/icd.d");
            json_files(&icd_dir)
                .into_iter()
                .find(|name| match manifest_cpu(name, prefix) {
                    Some(Some(cpu)) => mesa_cpu_arch(cpu).unwrap_or(cpu) == arch,
                    Some(None) => neutral_manifest_fits(&icd_dir.join(name), arch),
                    None => false,
                })
                .map(|name| icd_dir.join(name).to_string_lossy().into_owned())
        })
    })
}

/// The architecture in a manifest's name: `Some(None)` for `<prefix>.json`,
/// `Some(Some(cpu))` for `<prefix>.<cpu>.json`, `None` for any other name
/// (`intel_icd_debug.json`, or `intel_hasvk_icd.x86_64.json` under the
/// prefix `intel_icd`).
fn manifest_cpu<'a>(name: &'a str, prefix: &str) -> Option<Option<&'a str>> {
    let rest = name.strip_prefix(prefix)?.strip_suffix(".json")?;
    if rest.is_empty() {
        return Some(None);
    }
    let cpu = rest.strip_prefix('.')?;
    (!cpu.is_empty() && !cpu.contains('.')).then_some(Some(cpu))
}

/// Rust's name (`std::env::consts::ARCH`) for the Meson `host_machine.cpu()`
/// that ends Mesa's per-architecture manifest names. `None` for a cpu this
/// table doesn't know, which then fits only an `arch` of the same name.
fn mesa_cpu_arch(cpu: &str) -> Option<&'static str> {
    Some(match cpu {
        "x86_64" | "amd64" => "x86_64",
        "i386" | "i486" | "i586" | "i686" | "x86" => "x86",
        "aarch64" | "arm64" => "aarch64",
        c if c.starts_with("arm") => "arm",
        c if c.starts_with("ppc64") || c.starts_with("powerpc64") => "powerpc64",
        "riscv64" => "riscv64",
        "loongarch64" => "loongarch64",
        "s390x" => "s390x",
        _ => return None,
    })
}

/// The most of a manifest Qrec reads (Mesa's are about 150 bytes).
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

/// Whether a manifest with no architecture in its name is for `arch`: its
/// `ICD.library_arch` ("32" or "64"), else its `ICD.library_path`. A bare
/// name fits: the loader finds it on this process's own library path, so it
/// is this architecture's. A path, absolute or relative to the manifest's
/// dir (the loader's rule), must be an ELF library of `arch`. What can't be
/// read or told apart fits, as before.
fn neutral_manifest_fits(manifest: &Path, arch: &str) -> bool {
    let icd = regular_file(manifest)
        .and_then(|file| {
            let mut text = String::new();
            file.take(MAX_MANIFEST_BYTES)
                .read_to_string(&mut text)
                .ok()?;
            serde_json::from_str::<serde_json::Value>(&text).ok()
        })
        .and_then(|json| json.get("ICD").cloned());
    let Some(icd) = icd else { return true };
    let field = |key: &str| icd.get(key).and_then(serde_json::Value::as_str);
    // As the loader reads it: a value that starts with "32" or "64" (Mesa
    // writes just that); any other says nothing.
    let bits = field("library_arch").and_then(|value| {
        ["32", "64"]
            .into_iter()
            .find(|bits| value.starts_with(bits))
    });
    if let (Some(bits), Some(width)) = (bits, arch_bits(arch)) {
        return bits == width;
    }
    let Some(library) = field("library_path") else {
        return true;
    };
    if !library.contains('/') {
        return true;
    }
    // Path::join keeps an absolute path as it is; a relative one starts at
    // the manifest's dir, as the Vulkan loader resolves it.
    let path = manifest.parent().unwrap_or(Path::new("/")).join(library);
    let mut head = [0u8; 20];
    match regular_file(&path).map(|mut file| file.read_exact(&mut head)) {
        Some(Ok(())) => elf_arch(&head).is_none_or(|found| found == arch),
        _ => true,
    }
}

/// `path` opened for reading when it is a regular file (symlinks followed).
/// Checked before the open: a manifest that names a device or a FIFO must
/// not make `main()` open a GPU or wait for a writer.
fn regular_file(path: &Path) -> Option<fs::File> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    fs::File::open(path).ok()
}

/// The pointer width of a Rust `arch`, as a manifest's `library_arch` says
/// it.
fn arch_bits(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" | "aarch64" | "powerpc64" | "riscv64" | "loongarch64" | "s390x" | "mips64"
        | "sparc64" => Some("64"),
        "x86" | "arm" | "powerpc" | "mips" | "riscv32" => Some("32"),
        _ => None,
    }
}

/// An ELF file's architecture (Rust's name) from its first 20 bytes:
/// `EI_CLASS`, `EI_DATA` and `e_machine`. `None` when it isn't ELF or the
/// machine isn't one of these.
fn elf_arch(head: &[u8; 20]) -> Option<&'static str> {
    if head[..4] != *b"\x7fELF" {
        return None;
    }
    let machine = match head[5] {
        1 => u16::from_le_bytes([head[18], head[19]]),
        2 => u16::from_be_bytes([head[18], head[19]]),
        _ => return None,
    };
    Some(match (head[4], machine) {
        (2, 62) => "x86_64",
        (1, 3) => "x86",
        (2, 183) => "aarch64",
        (1, 40) => "arm",
        (2, 243) => "riscv64",
        (2, 21) => "powerpc64",
        (2, 22) => "s390x",
        (2, 258) => "loongarch64",
        _ => return None,
    })
}

fn json_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| name.ends_with(".json"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// What `main()` knows before parsing arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GpuInputs {
    /// The project's `recording.vaapiDevice`.
    pub project_device: Option<String>,
    /// The user config's `encoder.vaapi_device`.
    pub config_device: Option<String>,
    /// Also pin EGL and set `GDK_DISABLE` (the GUI).
    pub for_gui: bool,
    /// The AppImage's folder when Qrec runs from one ([`appimage_dir`]).
    pub appdir: Option<String>,
}

impl GpuInputs {
    /// Reads the devices from the project named by `--project DIR` (or the
    /// current directory, when it holds `qrec.json`) and from the user
    /// config. Unreadable files count as "not configured".
    pub fn discover(args: &[OsString], for_gui: bool) -> Self {
        let cwd = std::env::current_dir().ok();
        let project_device =
            project_dir_from_args(args, cwd.as_deref()).and_then(|dir| project_va_device(&dir));
        let env = crate::paths::Env::from_process();
        let config_device = crate::paths::UserDirs::resolve(&env)
            .ok()
            .and_then(|dirs| config_va_device(&dirs.config_file()));
        let exe = std::env::current_exe().ok();
        Self {
            project_device,
            config_device,
            for_gui,
            appdir: appimage_dir(std::env::var_os("APPDIR").as_deref(), exe.as_deref()),
        }
    }
}

/// `$APPDIR` (`appdir`) when it holds this executable (`exe`): Qrec runs
/// from that AppImage, its FUSE mount or the folder it extracted itself to.
/// An `APPDIR` another AppImage leaked into what it starts (a terminal's)
/// doesn't count, nor a relative one. Symlinks are resolved on both sides.
pub fn appimage_dir(appdir: Option<&OsStr>, exe: Option<&Path>) -> Option<String> {
    let dir = Path::new(appdir?);
    let exe = exe?;
    if !dir.is_absolute() {
        return None;
    }
    let resolved = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    (exe.starts_with(dir) || resolved(exe).starts_with(resolved(dir)))
        .then(|| dir.to_string_lossy().into_owned())
}

/// The project directory a command line refers to: `--project DIR` /
/// `--project=DIR` (relative to `cwd`), else `cwd` when it holds `qrec.json`.
pub fn project_dir_from_args(args: &[OsString], cwd: Option<&Path>) -> Option<PathBuf> {
    let mut iter = args.iter().skip(1);
    let mut explicit = None;
    while let Some(arg) = iter.next() {
        let Some(text) = arg.to_str() else { continue };
        if text == "--" {
            break;
        }
        if text == "--project" {
            explicit = iter.next().map(PathBuf::from);
        } else if let Some(value) = text.strip_prefix("--project=") {
            explicit = Some(PathBuf::from(value));
        }
    }
    match explicit {
        Some(dir) if dir.is_absolute() => Some(dir),
        Some(dir) => cwd.map(|cwd| cwd.join(dir)),
        None => cwd
            .filter(|cwd| cwd.join(qrec_core::PROJECT_FILE).is_file())
            .map(Path::to_path_buf),
    }
}

/// Files bigger than this aren't read here (a project file is small).
const MAX_FILE_BYTES: u64 = 64 << 20;

fn read_small(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    fs::read(path).ok()
}

/// `recording.vaapiDevice` of `<dir>/qrec.json`, if set.
pub fn project_va_device(project_dir: &Path) -> Option<String> {
    let bytes = read_small(&project_dir.join(qrec_core::PROJECT_FILE))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    value
        .get("recording")?
        .get("vaapiDevice")?
        .as_str()
        .map(str::to_owned)
}

/// `encoder.vaapi_device` of a `config.toml`, if set.
///
/// A deliberately narrow reader (the shell has no TOML parser and this runs
/// before anything else): it understands `[encoder]` tables, dotted
/// `encoder.vaapi_device` keys, basic and literal strings and comments.
pub fn config_va_device(config_file: &Path) -> Option<String> {
    let bytes = read_small(config_file)?;
    toml_string_at(&String::from_utf8_lossy(&bytes), "encoder.vaapi_device")
}

fn toml_string_at(text: &str, dotted_key: &str) -> Option<String> {
    let normalize = |key: &str| -> String {
        key.split('.')
            .map(|part| part.trim().trim_matches('"').trim_matches('\''))
            .collect::<Vec<_>>()
            .join(".")
    };
    let mut table = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let header = line.split('#').next().unwrap_or(line).trim();
            let inner = header.trim_start_matches('[').trim_end_matches(']');
            table = normalize(inner);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = normalize(key);
        let full = if table.is_empty() {
            key
        } else {
            format!("{table}.{key}")
        };
        if full == dotted_key {
            return parse_toml_string(value.trim());
        }
    }
    None
}

fn parse_toml_string(value: &str) -> Option<String> {
    if let Some(rest) = value.strip_prefix('\'') {
        return rest.split_once('\'').map(|(s, _)| s.to_owned());
    }
    let rest = value.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

/// What [`prepare_gpu_env`] found and did, for logs and `qrec doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuReport {
    pub nodes: Vec<RenderNode>,
    pub choice: Option<VaChoice>,
    pub changes: Vec<EnvChange>,
    pub notes: Vec<String>,
    /// Whether `changes` were applied to this process's environment.
    pub applied: bool,
}

impl GpuReport {
    /// What changed and why, a line each, as `qrec doctor` and the logs
    /// print it: "set LIBVA_DRIVER_NAME=iHD (was nvidia)", then the notes.
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .changes
            .iter()
            .map(|c| match &c.previous {
                Some(previous) => format!("set {}={} (was {previous})", c.key, c.value),
                None => format!("set {}={}", c.key, c.value),
            })
            .collect();
        if !self.applied && !self.changes.is_empty() {
            lines.push("those changes were not applied (more than one thread)".to_owned());
        }
        lines.extend(self.notes.iter().cloned());
        lines
    }

    /// The EGL vendor file Qrec pinned in this process
    /// (`__EGL_VENDOR_LIBRARY_FILENAMES`, set), if it pinned one: the
    /// window's renderer line warns when GL draws in software through it.
    pub fn egl_pin(&self) -> Option<&str> {
        if !self.applied {
            return None;
        }
        self.changes
            .iter()
            .find(|c| c.key == EGL_VENDOR_FILES)
            .map(|c| c.value.as_str())
    }
}

static STARTUP_REPORT: OnceLock<GpuReport> = OnceLock::new();

/// The report of the first [`prepare_gpu_env`] call in this process.
pub fn startup_report() -> Option<&'static GpuReport> {
    STARTUP_REPORT.get()
}

static STARTUP_RESTORES: OnceLock<Vec<EnvRestore>> = OnceLock::new();

/// What undoes the variables [`prepare_gpu_env`] set in this process,
/// whichever step planned them (the GPU's, GStreamer's registry and effect
/// paths, the plugin folders' copies): empty when it set none. The window
/// gives them back to the programs it starts for the user (A§8.10).
pub fn startup_restores() -> &'static [EnvRestore] {
    STARTUP_RESTORES.get().map_or(&[], Vec::as_slice)
}

/// Logs the startup report's lines ("gpu: set GDK_DISABLE=vulkan"), for a
/// process whose log is set up: [`prepare_gpu_env`] runs before any.
pub fn log_startup_report() {
    for line in startup_report().map(GpuReport::lines).unwrap_or_default() {
        tracing::info!("gpu: {line}");
    }
}

/// What `glGetString` says of the GL context current on this thread
/// ([`current_gl_strings`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlStrings {
    /// `GL_VENDOR`: "Intel", "Mesa", "NVIDIA Corporation".
    pub vendor: String,
    /// `GL_RENDERER`: "Mesa Intel(R) Graphics (ARL)", "llvmpipe (LLVM 19.1.7,
    /// 256 bits)".
    pub renderer: String,
    /// `GL_VERSION`: "4.6 (Core Profile) Mesa 26.3.2".
    pub version: String,
}

/// `GL_VENDOR`, `GL_RENDERER` and `GL_VERSION` of the GL context current on
/// this thread, for the window's renderer line (A§8.10). They come through
/// libepoxy, the GL loader GTK already loaded: `dlsym` finds its
/// `epoxy_glGetString`, a variable holding a function pointer in every
/// libepoxy build, so Qrec links no GL library of its own. Nothing here
/// creates a context or opens a device. `None` when libepoxy isn't in the
/// process or GL answers NULL.
///
/// # Safety
///
/// A GL context must be current on the calling thread, as GTK's is on its
/// main thread once the window drew a frame with GL
/// (`gdk::GLContext::current()` is `Some`). Without one, the call is
/// undefined: libepoxy may abort the process.
pub unsafe fn current_gl_strings() -> Option<GlStrings> {
    /// `glGetString`: `const GLubyte *glGetString(GLenum name)`.
    type GetString = unsafe extern "C" fn(u32) -> *const std::ffi::c_char;
    const GL_VENDOR: u32 = 0x1F00;
    const GL_RENDERER: u32 = 0x1F01;
    const GL_VERSION: u32 = 0x1F02;
    // SAFETY: dlsym only looks the name up in the process's global scope.
    let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"epoxy_glGetString".as_ptr()) };
    if symbol.is_null() {
        return None;
    }
    // SAFETY: the symbol is libepoxy's pointer-sized variable; its value is
    // its resolver until GL's first call, then GL's `glGetString` (NULL
    // reads as `None`). libepoxy writes it only from the thread that calls
    // GL, this one.
    let get = unsafe { symbol.cast::<Option<GetString>>().read() }?;
    let read = |name: u32| -> Option<String> {
        // SAFETY: a GL context is current on this thread (the caller's
        // contract); `glGetString` returns NULL or a NUL-terminated string
        // the driver keeps.
        let text = unsafe { get(name) };
        // SAFETY: not NULL, and NUL-terminated (above).
        (!text.is_null()).then(|| {
            unsafe { std::ffi::CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned()
        })
    };
    Some(GlStrings {
        vendor: read(GL_VENDOR)?,
        renderer: read(GL_RENDERER)?,
        version: read(GL_VERSION)?,
    })
}

/// Resolves the VA device and sets the GPU variables (A§8.10).
///
/// **Call it at the very top of `main()`, before any thread, GTK or
/// GStreamer call.** Setting variables is only sound while the process has
/// one thread; when `/proc/self/task` shows more (or can't be read), nothing
/// is changed and the report says so (`applied: false`).
pub fn prepare_gpu_env(inputs: &GpuInputs) -> GpuReport {
    let nodes = render_nodes();
    // Whether NVIDIA drives a screen: read in every process, since it
    // decides the Vulkan pin, every process's, as well as the window's EGL.
    let cards = drm_cards();
    let choice = effective_va_device(
        inputs.project_device.as_deref(),
        inputs.config_device.as_deref(),
        &nodes,
    );
    let appdir = inputs.appdir.as_deref();
    let data_dirs = graphics_data_dirs(std::env::var("XDG_DATA_DIRS").ok().as_deref(), appdir);
    let access = node_access(&nodes);
    let chosen_vendor = choice.as_ref().and_then(|c| c.vendor);
    let va_driver = choice
        .as_ref()
        .and_then(|c| node_for(&c.device, &nodes))
        .and_then(|node| {
            libva_driver_for(node.vendor?, node.device_id, &VaDrivers::from_process())
        });
    let env = |key: &str| std::env::var(key).ok();
    let plan = plan_gpu_env(&GpuEnvInputs {
        choice: choice.as_ref(),
        nodes: &nodes,
        for_gui: inputs.for_gui,
        env: &env,
        mesa_egl_vendor: find_mesa_egl_vendor(&data_dirs),
        vulkan_icd: chosen_vendor
            .and_then(|v| find_vulkan_icd(&data_dirs, v, std::env::consts::ARCH)),
        va_driver,
        appdir,
        access: &access,
        cards: &cards,
    });
    let gst = plan_gst_env(&env);
    let mut changes = plan.changes;
    changes.extend(gst.changes);
    let mut notes = plan.notes;
    notes.extend(gst.notes);
    // The copies of GStreamer's plugin folders must exist before its first
    // scan, and are built only where the variables can be set: in a
    // single-threaded process.
    let threads = thread_count();
    let plugins = gst_plugins::prepare(threads == Some(1));
    changes.extend(plugins.changes);
    notes.extend(plugins.notes);
    let applied = match apply_changes(&changes, threads) {
        Ok(restores) => {
            let _ = STARTUP_RESTORES.set(restores);
            true
        }
        Err(note) => {
            notes.push(note);
            false
        }
    };
    // GStreamer writes its registry there once it initializes, later.
    if applied
        && let Some(registry) = changes.iter().find(|c| c.key == GST_REGISTRY)
        && let Some(dir) = Path::new(&registry.value).parent()
        && let Err(e) = fs::create_dir_all(dir)
    {
        notes.push(format!("can't create {}: {e}", dir.display()));
    }
    // Logged once the process has a log ([`log_startup_report`]).
    let report = GpuReport {
        nodes,
        choice,
        changes,
        notes,
        applied,
    };
    let _ = STARTUP_REPORT.set(report.clone());
    report
}

/// Sets `changes` when `threads` says the process is single-threaded, and
/// returns what undoes them, read just before ([`env_restores`]);
/// otherwise changes nothing and says why.
fn apply_changes(changes: &[EnvChange], threads: Option<usize>) -> Result<Vec<EnvRestore>, String> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    match threads {
        Some(1) => {
            let restores = env_restores(changes, &|key| std::env::var_os(key));
            for change in changes {
                // SAFETY: the process has exactly one thread (checked by the
                // caller just before), so no other thread can read or write
                // the environment concurrently.
                unsafe { std::env::set_var(&change.key, &change.value) };
            }
            Ok(restores)
        }
        other => Err(format!(
            "the GPU variables were not set: the process already runs {} threads",
            other.map_or_else(|| "an unknown number of".to_owned(), |n| n.to_string())
        )),
    }
}

/// The number of threads of this process (`/proc/self/task` entries).
fn thread_count() -> Option<usize> {
    fs::read_dir("/proc/self/task")
        .ok()
        .map(|entries| entries.count())
}

/// Which VA H.264 encoder an element factory is, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaH264Kind {
    /// `va…h264enc` (`vah264enc`, `varenderD129h264enc`): the encode slice
    /// entrypoint.
    Full,
    /// `va…h264lpenc`: the low-power (VDENC) one, the only H.264 encoder of
    /// Intel Arc, Meteor Lake and newer.
    LowPower,
}

/// The [`VaH264Kind`] of a factory name; `None` for anything that isn't a
/// VA H.264 encoder of GStreamer's VA plugin (`vah264dec`, `vah265enc`,
/// `x264enc`, `nvh264enc`, gstreamer-vaapi's `vaapih264enc`, which has no
/// `device-path`).
pub fn va_h264_kind(name: &str) -> Option<VaH264Kind> {
    let rest = name.strip_prefix("va")?;
    if rest.starts_with("api") {
        None
    } else if rest.ends_with("h264lpenc") {
        Some(VaH264Kind::LowPower)
    } else if rest.ends_with("h264enc") {
        Some(VaH264Kind::Full)
    } else {
        None
    }
}

/// The VA H.264 encoders bound to one render node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VaH264Factories {
    /// Its `va*h264enc`.
    pub full: Option<String>,
    /// Its `va*h264lpenc`.
    pub low_power: Option<String>,
}

/// The `va*h264enc` and `va*h264lpenc` factories whose `device-path` is
/// `device` (A§8.10): VA elements are registered per render node and the
/// first usable node gets the plain `vah264enc` / `vah264lpenc` names, so
/// the name alone says nothing.
///
/// Reading `device-path` instantiates each candidate element but doesn't
/// open its device (the VA display is opened on the NULL→READY change).
/// Needs GStreamer initialized and `LIBVA_DRIVER_NAME` set first.
#[cfg(feature = "gst")]
pub fn va_h264_factories_for(device: &str) -> VaH264Factories {
    use gst::prelude::*;

    let wanted = fs::canonicalize(device).unwrap_or_else(|_| PathBuf::from(device));
    let mut names: Vec<(String, VaH264Kind)> = gst::Registry::get()
        .features(gst::ElementFactory::static_type())
        .into_iter()
        .filter_map(|f| {
            let name = f.name().to_string();
            va_h264_kind(&name).map(|kind| (name, kind))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    let bound = |name: &str| {
        let Ok(element) = gst::ElementFactory::make(name).build() else {
            return false;
        };
        if element.find_property("device-path").is_none() {
            return false;
        }
        let path: Option<String> = element.property("device-path");
        path.is_some_and(|p| fs::canonicalize(&p).unwrap_or_else(|_| PathBuf::from(&p)) == wanted)
    };
    let find = |want: VaH264Kind| {
        names
            .iter()
            .filter(|(_, kind)| *kind == want)
            .map(|(name, _)| name)
            .find(|name| bound(name))
            .cloned()
    };
    VaH264Factories {
        full: find(VaH264Kind::Full),
        low_power: find(VaH264Kind::LowPower),
    }
}

/// GStreamer's software H.264 record encoders, from the registry (no
/// plugin is loaded). Needs GStreamer initialized.
#[cfg(feature = "gst")]
pub fn software_h264_encoders() -> GstH264Caps {
    let has = |name| gst::ElementFactory::find(name).is_some();
    GstH264Caps {
        x264: has("x264enc"),
        openh264: has("openh264enc"),
    }
}

// ------------------------------------------------------------ probe child

/// Set on a `qrec` child process to make it a GPU probe (A§8.10: probes
/// that touch a render node run as child processes with a 10 s timeout):
/// `h264-encoders:<render node>`, or `h264-encoders` without one.
pub const PROBE_ENV: &str = "QREC_GPU_PROBE";

/// How long a probe child may run.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// A probe a child process runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// The H.264 encoders GStreamer records with: [`software_h264_encoders`]
    /// and, given a node, [`va_h264_factories_for`] it. GStreamer's plugin
    /// scan, which may run with the init, opens every render node.
    H264Encoders { device: Option<String> },
}

impl Probe {
    /// The [`PROBE_ENV`] value.
    pub fn env_value(&self) -> String {
        match self {
            Probe::H264Encoders {
                device: Some(device),
            } => format!("h264-encoders:{device}"),
            Probe::H264Encoders { device: None } => "h264-encoders".to_owned(),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.split_once(':') {
            None if value == "h264-encoders" => Some(Probe::H264Encoders { device: None }),
            Some(("h264-encoders", device)) if !device.is_empty() => Some(Probe::H264Encoders {
                device: Some(device.to_owned()),
            }),
            _ => None,
        }
    }

    /// The render node the probe opens on purpose, if any.
    fn device(&self) -> Option<&str> {
        match self {
            Probe::H264Encoders { device } => device.as_deref(),
        }
    }
}

/// What a probe child prints (one JSON line on stdout).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeAnswer {
    /// The `va*h264enc` bound to the node, if any.
    pub factory: Option<String>,
    /// The `va*h264lpenc` bound to the node, if any.
    #[serde(default)]
    pub lp_factory: Option<String>,
    /// x264enc and openh264enc; `None` when the probe couldn't tell.
    #[serde(default)]
    pub software: Option<GstH264Caps>,
    /// Why the probe couldn't answer.
    pub error: Option<String>,
}

/// **Call first thing in `main()`** (before [`prepare_gpu_env`]): when this
/// process was started as a probe child ([`PROBE_ENV`]), runs the probe,
/// prints its [`ProbeAnswer`] and exits; otherwise returns at once. The
/// parent already gave the child its `LIBVA_DRIVER_NAME`: the probed
/// node's ([`child_libva_driver`]: the parent's own when it fits), or the
/// parent's own without a node ([`run_probe_child`]).
pub fn run_probe_if_requested() {
    let Some(value) = std::env::var_os(PROBE_ENV) else {
        return;
    };
    let (answer, code) = match Probe::parse(&value.to_string_lossy()) {
        Some(probe) => run_probe(&probe),
        None => (
            ProbeAnswer {
                error: Some(format!("unknown probe {value:?}")),
                ..ProbeAnswer::default()
            },
            2,
        ),
    };
    println!("{}", serde_json::to_string(&answer).unwrap_or_default());
    std::process::exit(code);
}

fn run_probe(probe: &Probe) -> (ProbeAnswer, i32) {
    match probe {
        #[cfg(feature = "gst")]
        Probe::H264Encoders { device } => match crate::gst_init::init() {
            Ok(()) => {
                let va = device
                    .as_deref()
                    .map(va_h264_factories_for)
                    .unwrap_or_default();
                (
                    ProbeAnswer {
                        factory: va.full,
                        lp_factory: va.low_power,
                        software: Some(software_h264_encoders()),
                        error: None,
                    },
                    0,
                )
            }
            Err(e) => (
                ProbeAnswer {
                    error: Some(e.to_string()),
                    ..ProbeAnswer::default()
                },
                crate::gst_init::EXIT_CODE,
            ),
        },
        #[cfg(not(feature = "gst"))]
        Probe::H264Encoders { .. } => (
            ProbeAnswer {
                error: Some("this qrec was built without GStreamer".into()),
                ..ProbeAnswer::default()
            },
            5,
        ),
    }
}

/// Runs `probe` in a child `exe` (the `qrec` binary: `std::env::current_exe()`)
/// that calls [`run_probe_if_requested`], with the probed node's
/// `LIBVA_DRIVER_NAME` ([`child_libva_driver`]: this process's, which
/// `main()` pinned, when it fits the node's vendor, else the node's), so
/// the child loads the driver the host records with and GStreamer's
/// registry, which notes the variable for the VA plugin, isn't rescanned
/// and rewritten by the child and again by the host each time one of them
/// starts. One child: no other driver is tried, since GStreamer's VA
/// plugin registers no encoder with `i965` (blocklisted unless
/// `GST_VA_ALL_DRIVERS` is set) and a second driver would rewrite that
/// registry. Without a node the child keeps this process's. An NVIDIA node
/// is refused: NVIDIA has no VA-API encoder (A§8.10).
///
/// stdin is null, stdout goes to a temp file (no pipe to stall), stderr to
/// `log` (or nowhere); the child gets its own process group, which is
/// killed (SIGTERM, then SIGKILL after 2 s) when it outlives `timeout`.
/// Never waits longer than `timeout` + 4 s.
pub fn run_probe_child(
    exe: &Path,
    probe: &Probe,
    log: Option<&Path>,
    timeout: Duration,
) -> Result<ProbeAnswer, String> {
    let nodes = render_nodes();
    let node = probe.device().and_then(|device| node_for(device, &nodes));
    let inherited = std::env::var(LIBVA_DRIVER_NAME).ok();
    let drivers = VaDrivers::from_process();
    probe_node(
        exe,
        probe,
        node,
        inherited.as_deref(),
        &drivers,
        log,
        timeout,
    )
}

/// [`run_probe_child`] on `node` (the probe's device as sysfs lists it),
/// with this process's `LIBVA_DRIVER_NAME` (`inherited`) and libva's
/// driver files (`drivers`).
fn probe_node(
    exe: &Path,
    probe: &Probe,
    node: Option<&RenderNode>,
    inherited: Option<&str>,
    drivers: &VaDrivers,
    log: Option<&Path>,
    timeout: Duration,
) -> Result<ProbeAnswer, String> {
    if let Some(node) = node.filter(|n| n.vendor == Some(VENDOR_NVIDIA)) {
        return Err(format!(
            "{} is an NVIDIA node, which is never probed: NVIDIA has no VA-API encoder",
            node.path
        ));
    }
    let driver = node.and_then(|n| child_libva_driver(n, inherited, drivers));
    spawn_probe(exe, probe, driver.as_deref(), log, timeout)
}

/// One probe child, given `driver` as its `LIBVA_DRIVER_NAME` (else it
/// keeps this process's).
fn spawn_probe(
    exe: &Path,
    probe: &Probe,
    driver: Option<&str>,
    log: Option<&Path>,
    timeout: Duration,
) -> Result<ProbeAnswer, String> {
    use std::io::{Seek, SeekFrom};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut stdout = tempfile::tempfile().map_err(|e| format!("can't create a temp file: {e}"))?;
    let stderr = match log {
        Some(path) => fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map(Stdio::from)
            .map_err(|e| format!("can't open {}: {e}", path.display()))?,
        None => Stdio::null(),
    };
    let mut command = Command::new(exe);
    command
        .env(PROBE_ENV, probe.env_value())
        .stdin(Stdio::null())
        .stdout(
            stdout
                .try_clone()
                .map_err(|e| format!("can't dup the temp file: {e}"))?,
        )
        .stderr(stderr)
        .process_group(0);
    // SAFETY: the closure runs in the forked child before exec and only
    // makes async-signal-safe system calls (close_range or fcntl).
    unsafe {
        command.pre_exec(|| {
            // Only its stdio crosses: nothing Qrec inherited (A§8.7).
            crate::proc::close_on_exec_from(3);
            Ok(())
        });
    }
    if let Some(driver) = driver {
        command.env(LIBVA_DRIVER_NAME, driver);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("can't start the probe {}: {e}", exe.display()))?;
    let status = match wait_with_deadline(&mut child, timeout) {
        Some(status) => status,
        None => {
            kill_group(child);
            return Err(format!(
                "the GPU probe didn't finish within {} s (a hung driver?)",
                timeout.as_secs()
            ));
        }
    };
    let mut text = String::new();
    stdout
        .seek(SeekFrom::Start(0))
        .and_then(|_| stdout.read_to_string(&mut text))
        .map_err(|e| format!("can't read the probe's answer: {e}"))?;
    let answer = text
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<ProbeAnswer>(line).ok());
    match answer {
        Some(answer) => Ok(answer),
        None => Err(format!("the GPU probe failed ({status}) without an answer")),
    }
}

fn wait_with_deadline(
    child: &mut std::process::Child,
    timeout: Duration,
) -> Option<std::process::ExitStatus> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => return None,
        }
    }
}

/// SIGTERM to the child's process group, SIGKILL after 2 s, then at most
/// 2 s more of waiting; a child that still lives is left to a reaper thread.
fn kill_group(mut child: std::process::Child) {
    let pgid = child.id() as i32;
    // SAFETY: kill(2) with a negative pid signals the process group the
    // child leads (it was spawned with process_group(0)); no memory is shared.
    unsafe { libc::kill(-pgid, libc::SIGTERM) };
    if wait_with_deadline(&mut child, Duration::from_secs(2)).is_some() {
        return;
    }
    // SAFETY: as above.
    unsafe { libc::kill(-pgid, libc::SIGKILL) };
    if wait_with_deadline(&mut child, Duration::from_secs(2)).is_some() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("qrec-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(n: u32, vendor: Option<u16>) -> RenderNode {
        RenderNode {
            path: format!("/dev/dri/renderD{n}"),
            vendor,
            device_id: None,
            driver: None,
        }
    }

    /// Render nodes in a fake `/sys/class/drm`: name, PCI vendor and device
    /// ids (`-`: no file, as for a GPU that isn't on PCI), kernel driver.
    fn fake_sysfs(dir: &Path, nodes: &[(&str, &str, &str, &str)]) {
        for (name, vendor, device_id, driver) in nodes {
            let device = dir.join(name).join("device");
            fs::create_dir_all(&device).unwrap();
            for (file, value) in [("vendor", vendor), ("device", device_id)] {
                if *value != "-" {
                    fs::write(device.join(file), format!("{value}\n")).unwrap();
                }
            }
            let target = dir.join("drivers").join(driver);
            fs::create_dir_all(&target).unwrap();
            std::os::unix::fs::symlink(&target, device.join("driver")).unwrap();
        }
        // Not render nodes.
        fs::create_dir_all(dir.join("card0")).unwrap();
        fs::create_dir_all(dir.join("renderDx")).unwrap();
    }

    /// A GPU in a fake sysfs ([`fake_drm`]).
    #[derive(Clone, Copy)]
    struct Gpu {
        /// Its PCI device under `/sys/devices` (`pci0000:00/0000:00:02.0`).
        pci: &'static str,
        /// Its `vendor`, `device` and `class` (`?`: can't be read).
        ids: [&'static str; 3],
        /// `boot_vga`: `1`, `0`, `-` (no file: not a VGA-class device) or
        /// `?` (there, but it can't be read).
        boot_vga: &'static str,
        /// Its kernel driver.
        driver: &'static str,
        /// Its `cardN` and `renderDN` numbers.
        card: u32,
        render: u32,
        /// Its connectors with their `status` (`?`: can't be read).
        connectors: &'static [(&'static str, &'static str)],
    }

    /// This dev box (2026-12-19): NVIDIA's offload GPU, a 3D controller
    /// (no `boot_vga`) with no connector, and the Intel iGPU it boots on,
    /// with the laptop's screen (eDP-1) connected.
    const DEV_BOX: [Gpu; 2] = [
        Gpu {
            pci: "pci0000:00/0000:00:01.0/0000:01:00.0",
            ids: ["0x10de", "0x2db8", "0x030200"],
            boot_vga: "-",
            driver: "nvidia",
            card: 0,
            render: 129,
            connectors: &[],
        },
        Gpu {
            pci: "pci0000:00/0000:00:02.0",
            ids: ["0x8086", "0x7d51", "0x030000"],
            boot_vga: "1",
            driver: "i915",
            card: 1,
            render: 128,
            connectors: &[
                ("DP-1", "disconnected"),
                ("DP-2", "disconnected"),
                ("eDP-1", "connected"),
                ("HDMI-A-1", "disconnected"),
            ],
        },
    ];

    /// Writes `gpus` into a fake sysfs under `root`, laid out as the kernel
    /// does, and returns its `class/drm`. Each PCI device under `devices/`
    /// holds its attributes, a `driver` link, and `drm/cardN` (its
    /// connectors inside) and `drm/renderDN`, whose `device` links lead
    /// back to it; `class/drm` links to the card, the render node and each
    /// connector, next to `version`. An attribute that can't be read (`?`)
    /// is a folder: reading it fails, even as root.
    fn fake_drm(root: &Path, gpus: &[Gpu]) -> PathBuf {
        use std::os::unix::fs::symlink;
        let class = root.join("class/drm");
        fs::create_dir_all(&class).unwrap();
        fs::write(class.join("version"), "drm 1.1.0 20060810\n").unwrap();
        let attribute = |path: &Path, value: &str| {
            if value == "?" {
                fs::create_dir_all(path).unwrap();
            } else {
                fs::write(path, format!("{value}\n")).unwrap();
            }
        };
        for gpu in gpus {
            let device = root.join("devices").join(gpu.pci);
            fs::create_dir_all(&device).unwrap();
            for (file, value) in ["vendor", "device", "class"].into_iter().zip(gpu.ids) {
                attribute(&device.join(file), value);
            }
            if gpu.boot_vga != "-" {
                attribute(&device.join("boot_vga"), gpu.boot_vga);
            }
            let driver = root.join("bus/pci/drivers").join(gpu.driver);
            fs::create_dir_all(&driver).unwrap();
            symlink(&driver, device.join("driver")).unwrap();
            // `drm/card1/device` -> `../../../0000:00:02.0`, as in sysfs.
            let address = Path::new(gpu.pci).file_name().unwrap();
            let back = Path::new("../../..").join(address);
            let in_class = |path: &str| Path::new("../../devices").join(gpu.pci).join(path);
            let card = format!("card{}", gpu.card);
            for name in [card.clone(), format!("renderD{}", gpu.render)] {
                fs::create_dir_all(device.join("drm").join(&name)).unwrap();
                symlink(&back, device.join("drm").join(&name).join("device")).unwrap();
                symlink(in_class(&format!("drm/{name}")), class.join(&name)).unwrap();
            }
            for (connector, status) in gpu.connectors {
                let name = format!("{card}-{connector}");
                let inside = format!("drm/{card}/{name}");
                fs::create_dir_all(device.join(&inside)).unwrap();
                attribute(&device.join(&inside).join("status"), status);
                symlink(in_class(&inside), class.join(&name)).unwrap();
            }
        }
        class
    }

    fn drm_card(
        name: &str,
        vendor: Option<u16>,
        boot_vga: Option<bool>,
        connected: &[&str],
    ) -> DrmCard {
        DrmCard {
            name: name.into(),
            vendor,
            boot_vga,
            connected: connected.iter().map(|c| (*c).to_owned()).collect(),
        }
    }

    /// A libva driver directory holding these drivers' files.
    fn fake_drivers(dir: &Path, names: &[&str]) -> VaDrivers {
        let dri = dir.join("dri");
        fs::create_dir_all(&dri).unwrap();
        for name in names {
            fs::write(dri.join(format!("{name}_drv_video.so")), "").unwrap();
        }
        VaDrivers::new(Some(&dri.to_string_lossy()))
    }

    #[test]
    fn scans_render_nodes_without_opening_devices() {
        let tmp = tempfile::tempdir().unwrap();
        fake_sysfs(
            tmp.path(),
            &[
                ("renderD129", "0x8086", "0x7d51", "i915"),
                ("renderD128", "0x10de", "0x2db8", "nvidia"),
                ("renderD130", "garbage", "-", "amdgpu"),
            ],
        );
        let nodes = scan_render_nodes(tmp.path(), Path::new("/dev/dri"));
        assert_eq!(
            nodes,
            vec![
                RenderNode {
                    path: "/dev/dri/renderD128".into(),
                    vendor: Some(VENDOR_NVIDIA),
                    device_id: Some(0x2db8),
                    driver: Some("nvidia".into())
                },
                RenderNode {
                    path: "/dev/dri/renderD129".into(),
                    vendor: Some(VENDOR_INTEL),
                    device_id: Some(0x7d51),
                    driver: Some("i915".into())
                },
                RenderNode {
                    path: "/dev/dri/renderD130".into(),
                    vendor: None,
                    device_id: None,
                    driver: Some("amdgpu".into())
                },
            ]
        );
        assert!(scan_render_nodes(&tmp.path().join("missing"), Path::new("/dev/dri")).is_empty());
    }

    /// The cards of a sysfs laid out as the kernel does (this dev box's):
    /// attributes alone, by card number, the connected connectors by name.
    /// Render nodes, `version` and connectors aren't cards, and a card's
    /// render node is the one whose `device` link leads to the same PCI
    /// device. What can't be read tells nothing.
    #[test]
    fn scans_drm_cards_without_opening_devices() {
        let tmp = tempfile::tempdir().unwrap();
        let class = fake_drm(tmp.path(), &DEV_BOX);
        assert_eq!(
            scan_cards(&class),
            [
                drm_card("card0", Some(VENDOR_NVIDIA), None, &[]),
                drm_card("card1", Some(VENDOR_INTEL), Some(true), &["eDP-1"]),
            ]
        );
        let nodes = scan_render_nodes(&class, Path::new("/dev/dri"));
        let found: Vec<(&str, Option<u16>)> =
            nodes.iter().map(|n| (n.path.as_str(), n.vendor)).collect();
        assert_eq!(
            found,
            [
                ("/dev/dri/renderD128", Some(VENDOR_INTEL)),
                ("/dev/dri/renderD129", Some(VENDOR_NVIDIA)),
            ]
        );
        let pci = |name: &str| fs::canonicalize(class.join(name).join("device")).unwrap();
        assert_eq!(pci("card0"), pci("renderD129"));
        assert_eq!(pci("card1"), pci("renderD128"));
        assert!(pci("card0").ends_with("0000:01:00.0"), "{:?}", pci("card0"));

        // card10's connectors aren't card1's; unreadable attributes, a
        // status of `unknown`, `boot_vga` 0: nothing known.
        let tmp = tempfile::tempdir().unwrap();
        type Connectors = &'static [(&'static str, &'static str)];
        let gpu = |pci: &'static str, card, render, boot_vga, connectors: Connectors| Gpu {
            pci,
            boot_vga,
            card,
            render,
            connectors,
            ..DEV_BOX[1]
        };
        let class = fake_drm(
            tmp.path(),
            &[
                gpu(
                    "pci0000:00/0000:03:00.0",
                    10,
                    138,
                    "0",
                    &[("DP-1", "connected"), ("Writeback-1", "unknown")],
                ),
                gpu(
                    "pci0000:00/0000:00:02.0",
                    1,
                    128,
                    "?",
                    &[
                        ("DP-1", "?"),
                        ("HDMI-A-1", "unknown"),
                        ("eDP-1", "connected"),
                    ],
                ),
                Gpu {
                    ids: ["?", "?", "?"],
                    ..gpu("pci0000:00/0000:04:00.0", 2, 129, "1", &[])
                },
            ],
        );
        assert_eq!(
            scan_cards(&class),
            [
                drm_card("card1", Some(VENDOR_INTEL), None, &["eDP-1"]),
                drm_card("card2", None, Some(true), &[]),
                drm_card("card10", Some(VENDOR_INTEL), Some(false), &["DP-1"]),
            ]
        );
        assert!(scan_cards(&tmp.path().join("missing")).is_empty());
    }

    /// An NVIDIA card drives a screen when a connector of its is connected
    /// or when it is the boot VGA device. Nothing else tells: another
    /// vendor's screens, NVIDIA's offload GPU (no `boot_vga` file, nothing
    /// connected), `boot_vga` 0, a card whose vendor can't be read.
    #[test]
    fn tells_when_nvidia_drives_a_screen() {
        let laptop = drm_card("card1", Some(VENDOR_INTEL), Some(true), &["eDP-1"]);
        let offload = drm_card("card0", Some(VENDOR_NVIDIA), None, &[]);
        assert_eq!(nvidia_display(&[offload.clone(), laptop.clone()]), None);
        assert_eq!(
            nvidia_display(&[
                drm_card("card0", Some(VENDOR_NVIDIA), Some(false), &[]),
                laptop.clone()
            ]),
            None
        );
        assert_eq!(
            nvidia_display(&[drm_card("card0", None, Some(true), &["DP-1"])]),
            None
        );
        assert_eq!(nvidia_display(&[]), None);
        assert_eq!(
            nvidia_display(&[drm_card(
                "card0",
                Some(VENDOR_NVIDIA),
                Some(true),
                &["DP-1", "HDMI-A-1"]
            )])
            .as_deref(),
            Some("card0: DP-1, HDMI-A-1 connected")
        );
        // nvidia-drm without modesetting lists no connector.
        assert_eq!(
            nvidia_display(&[drm_card("card0", Some(VENDOR_NVIDIA), Some(true), &[])]).as_deref(),
            Some("card0 is the boot VGA device")
        );
        // Reverse PRIME: a monitor on the offload GPU's port; any NVIDIA
        // card counts.
        let monitor = drm_card("card2", Some(VENDOR_NVIDIA), None, &["HDMI-A-1"]);
        assert_eq!(
            nvidia_display(&[laptop, offload, monitor]).as_deref(),
            Some("card2: HDMI-A-1 connected")
        );
    }

    /// The machines of issue #9 by their sysfs and libva driver files: the
    /// node `main()` picks and the `LIBVA_DRIVER_NAME` it sets there (a
    /// stat of the driver files, never a device opened). Intel gets iHD
    /// where it is installed, i965 on the chips only it drives (older than
    /// Broadwell, Cherry View) or where only it is; AMD radeonsi; NVIDIA,
    /// a virtual machine's GPU or none: nothing picked, nothing set.
    #[test]
    fn the_va_driver_follows_the_node_and_its_driver_files() {
        /// A render node in sysfs: name, vendor, device id, kernel driver.
        type Node = (&'static str, &'static str, &'static str, &'static str);
        struct Machine {
            name: &'static str,
            sysfs: &'static [Node],
            /// Its libva driver files.
            files: &'static [&'static str],
            /// The node picked and `LIBVA_DRIVER_NAME` set there
            /// (`renderD128=i965`), or nothing.
            expected: &'static str,
        }
        let machines = [
            Machine {
                name: "Haswell with only i965",
                sysfs: &[("renderD128", "0x8086", "0x0416", "i915")],
                files: &["i965"],
                expected: "renderD128=i965",
            },
            Machine {
                // Ubuntu installs both: iHD doesn't drive Haswell.
                name: "Haswell with both drivers",
                sysfs: &[("renderD128", "0x8086", "0x0416", "i915")],
                files: &["iHD", "i965"],
                expected: "renderD128=i965",
            },
            Machine {
                // A Broadwell-generation Atom iHD doesn't drive.
                name: "Cherry View with both drivers",
                sysfs: &[("renderD128", "0x8086", "0x22b0", "i915")],
                files: &["iHD", "i965"],
                expected: "renderD128=i965",
            },
            Machine {
                name: "Gen12 with iHD",
                sysfs: &[("renderD128", "0x8086", "0x9a49", "i915")],
                files: &["iHD", "i965"],
                expected: "renderD128=iHD",
            },
            Machine {
                // i965 doesn't drive Gen12 either, but it's what there is.
                name: "Gen12 with only i965",
                sysfs: &[("renderD128", "0x8086", "0x9a49", "i915")],
                files: &["i965"],
                expected: "renderD128=i965",
            },
            Machine {
                name: "Gen12 without a VA driver",
                sysfs: &[("renderD128", "0x8086", "0x9a49", "xe")],
                files: &[],
                expected: "renderD128=iHD",
            },
            Machine {
                name: "AMD and NVIDIA",
                sysfs: &[
                    ("renderD128", "0x10de", "0x2db8", "nvidia"),
                    ("renderD129", "0x1002", "0x73df", "amdgpu"),
                ],
                files: &["radeonsi"],
                expected: "renderD129=radeonsi",
            },
            Machine {
                name: "NVIDIA only",
                sysfs: &[("renderD128", "0x10de", "0x2db8", "nvidia")],
                files: &["iHD"],
                expected: "",
            },
            Machine {
                name: "virtio-gpu",
                sysfs: &[("renderD128", "0x1af4", "0x0010", "virtio_gpu")],
                files: &[],
                expected: "",
            },
            Machine {
                name: "no GPU",
                sysfs: &[],
                files: &[],
                expected: "",
            },
        ];
        for machine in machines {
            let name = machine.name;
            let tmp = tempfile::tempdir().unwrap();
            let sys = tmp.path().join("sys");
            fs::create_dir_all(&sys).unwrap();
            fake_sysfs(&sys, machine.sysfs);
            let drivers = fake_drivers(tmp.path(), machine.files);
            let nodes = scan_render_nodes(&sys, Path::new("/dev/dri"));
            let choice = effective_va_device(None, None, &nodes);
            let driver = choice
                .as_ref()
                .and_then(|c| node_for(&c.device, &nodes))
                .and_then(|n| libva_driver_for(n.vendor?, n.device_id, &drivers));
            let plan = plan_for(choice.as_ref(), &nodes, driver, &[]);
            let set = plan
                .changes
                .iter()
                .find(|c| c.key == LIBVA_DRIVER_NAME)
                .map(|c| c.value.as_str());
            let got = choice.as_ref().map_or_else(String::new, |c| {
                format!(
                    "{}={}",
                    c.device.trim_start_matches("/dev/dri/"),
                    set.unwrap_or("(unset)")
                )
            });
            assert_eq!(got, machine.expected, "{name}: {plan:?}");
            if machine.expected.is_empty() {
                assert!(set.is_none(), "{name}: {plan:?}");
                assert!(plan.notes[0].starts_with("no Intel or AMD render node"));
            }
        }
    }

    /// Where the h264_vaapi check failed with the node's driver, it runs
    /// again with Intel's other one: installed, and one that drives the
    /// chip (never iHD on a chip only i965 drives); never on AMD or NVIDIA.
    #[test]
    fn the_h264_vaapi_check_is_retried_with_intels_other_driver() {
        let tmp = tempfile::tempdir().unwrap();
        let both = fake_drivers(&tmp.path().join("both"), &["iHD", "i965", "radeonsi"]);
        let only_ihd = fake_drivers(&tmp.path().join("ihd"), &["iHD"]);
        let gpu = |vendor: u16, device_id: u16| RenderNode {
            device_id: Some(device_id),
            ..node(128, Some(vendor))
        };
        // Kaby Lake, whose free iHD build has no H.264 encoder: i965.
        let kaby_lake = gpu(VENDOR_INTEL, 0x5916);
        assert_eq!(retry_driver(&kaby_lake, "iHD", &both), Some("i965"));
        assert_eq!(retry_driver(&kaby_lake, "iHD", &only_ihd), None);
        // An inherited i965 on Tiger Lake, which i965 doesn't drive: iHD.
        assert_eq!(
            retry_driver(&gpu(VENDOR_INTEL, 0x9a49), "i965", &both),
            Some("iHD")
        );
        // A Haswell or a Cherry View: iHD doesn't drive them, i965 only
        // after an inherited iHD.
        for id in [0x0416, 0x22b0] {
            let old = gpu(VENDOR_INTEL, id);
            assert_eq!(retry_driver(&old, "i965", &both), None, "{id:#06x}");
            assert_eq!(retry_driver(&old, "iHD", &both), Some("i965"), "{id:#06x}");
        }
        for (vendor, failed) in [(VENDOR_AMD, "radeonsi"), (VENDOR_NVIDIA, "iHD")] {
            assert_eq!(retry_driver(&gpu(vendor, 0x73df), failed, &both), None);
        }
    }

    /// A VA export loads the driver its h264_vaapi check passed with: the
    /// node's, or the pick where only Intel's other driver passed, for
    /// that node and GPU only, while its file is installed. `main()` never
    /// loads the pick: GStreamer keeps the node's driver.
    #[test]
    fn exports_load_the_pick_for_its_node_and_gpu() {
        let tmp = tempfile::tempdir().unwrap();
        let drivers = fake_drivers(tmp.path(), &["iHD", "i965"]);
        let gpu = RenderNode {
            device_id: Some(0x5916),
            ..node(128, Some(VENDOR_INTEL))
        };
        let pick = VaDriverPick {
            device: gpu.path.clone(),
            device_id: gpu.device_id,
            driver: DRIVER_I965.into(),
        };
        assert_eq!(
            export_libva_driver(&gpu, Some("iHD"), &drivers, Some(&pick)).as_deref(),
            Some("i965")
        );
        assert_eq!(
            export_libva_driver(&gpu, Some("iHD"), &drivers, None).as_deref(),
            Some("iHD")
        );
        // Another GPU on that node, another node, or no i965 file: the
        // node's driver.
        let tmp = tempfile::tempdir().unwrap();
        let only_ihd = fake_drivers(tmp.path(), &["iHD"]);
        for (other, drivers) in [
            (
                RenderNode {
                    device_id: Some(0x9a49),
                    ..gpu.clone()
                },
                &drivers,
            ),
            (
                RenderNode {
                    path: "/dev/dri/renderD129".into(),
                    ..gpu.clone()
                },
                &drivers,
            ),
            (gpu.clone(), &only_ihd),
        ] {
            assert_eq!(
                export_libva_driver(&other, None, drivers, Some(&pick)).as_deref(),
                Some("iHD"),
                "{other:?}"
            );
        }
        // Never a driver of another vendor, nor anything for NVIDIA.
        let amd = RenderNode {
            device_id: gpu.device_id,
            ..node(128, Some(VENDOR_AMD))
        };
        assert_eq!(
            export_libva_driver(&amd, None, &drivers, Some(&pick)).as_deref(),
            Some("radeonsi")
        );
        let nvidia = node(128, Some(VENDOR_NVIDIA));
        assert_eq!(
            export_libva_driver(&nvidia, None, &drivers, Some(&pick)),
            None
        );
        // What main() pins ignores it.
        let nodes = [gpu.clone()];
        let choice = effective_va_device(None, None, &nodes).unwrap();
        let plan = plan_for(
            Some(&choice),
            &nodes,
            libva_driver_for(VENDOR_INTEL, gpu.device_id, &drivers),
            &[],
        );
        assert_eq!(plan.changes[0].value, "iHD");
    }

    /// Libva's directories: `LIBVA_DRIVERS_PATH`'s alone when it is set
    /// (absolute ones), else the standard ones that exist; only the drivers
    /// Qrec loads or keeps (r600, inherited) are looked for, the first
    /// directory's file winning.
    #[test]
    fn libva_driver_files_are_found_where_libva_looks() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        for (dir, names) in [
            (&a, &["i965"][..]),
            (&b, &["iHD", "i965", "nvidia", "r600"][..]),
        ] {
            fs::create_dir_all(dir).unwrap();
            for name in names {
                fs::write(dir.join(format!("{name}_drv_video.so")), "").unwrap();
            }
        }
        let path = format!("{}:relative:{}", a.display(), b.display());
        let drivers = VaDrivers::new(Some(&path));
        assert_eq!(drivers.dirs, [a.clone(), b.clone()]);
        assert_eq!(
            drivers.found.keys().map(String::as_str).collect::<Vec<_>>(),
            ["i965", "iHD", "r600"]
        );
        assert_eq!(
            drivers.file("i965"),
            Some(a.join("i965_drv_video.so").as_path())
        );
        assert_eq!(
            drivers.file("iHD"),
            Some(b.join("iHD_drv_video.so").as_path())
        );
        assert!(!drivers.has("nvidia") && !drivers.has("radeonsi"));
        // Unset: the standard directories, those that exist.
        let standard = VaDrivers::new(None);
        assert!(standard.dirs.iter().all(|d| d.is_dir()), "{standard:?}");
        assert!(standard_libva_dirs().contains(&PathBuf::from("/usr/lib/dri")));
        assert!(standard_libva_dirs().contains(&PathBuf::from("/run/opengl-driver/lib/dri")));
    }

    #[test]
    fn intel_generations_by_pci_device_id() {
        // Haswell, Ivy Bridge, Sandy Bridge, Bay Trail, Ironlake, G45, and
        // the Cherry View and Braswell Atoms.
        for id in [
            0x0416, 0x0a16, 0x0d26, 0x0166, 0x0126, 0x0f31, 0x0046, 0x2e22, 0x22b0, 0x22b1, 0x22b2,
            0x22b3,
        ] {
            assert!(intel_i965_only(id), "{id:#06x}");
        }
        // Broadwell, Broxton (0x0a84, a Haswell-like prefix), Skylake,
        // Apollo Lake, Kaby Lake, Tiger Lake, Alder Lake, Arc, Arrow Lake.
        for id in [
            0x1616, 0x0a84, 0x1916, 0x5a85, 0x5916, 0x9a49, 0x46a6, 0x56a0, 0x7d51,
        ] {
            assert!(!intel_i965_only(id), "{id:#06x}");
        }
        let none = VaDrivers::default();
        for id in [0x0416, 0x22b0] {
            assert_eq!(
                libva_driver_for(VENDOR_INTEL, Some(id), &none),
                Some("i965")
            );
        }
        assert_eq!(libva_driver_for(VENDOR_INTEL, None, &none), Some("iHD"));
        assert_eq!(libva_driver_for(VENDOR_NVIDIA, None, &none), None);
        assert_eq!(libva_driver_for(VENDOR_VIRTIO, None, &none), None);
        assert_eq!(other_intel_driver("iHD"), Some("i965"));
        assert_eq!(other_intel_driver("i965"), Some("iHD"));
        assert_eq!(other_intel_driver("radeonsi"), None);
    }

    #[test]
    fn effective_device_order_never_picks_nvidia_automatically() {
        let nodes = [
            node(128, Some(VENDOR_NVIDIA)),
            node(129, Some(VENDOR_INTEL)),
        ];
        let auto = effective_va_device(None, None, &nodes).unwrap();
        assert_eq!(
            auto,
            VaChoice {
                device: "/dev/dri/renderD129".into(),
                vendor: Some(VENDOR_INTEL),
                origin: DeviceOrigin::Auto
            }
        );
        let config = effective_va_device(None, Some("/dev/dri/renderD128"), &nodes).unwrap();
        assert_eq!(
            (config.origin, config.vendor),
            (DeviceOrigin::Config, Some(VENDOR_NVIDIA))
        );
        let project = effective_va_device(
            Some("/dev/dri/renderD129"),
            Some("/dev/dri/renderD128"),
            &nodes,
        )
        .unwrap();
        assert_eq!(project.origin, DeviceOrigin::Project);
        // Blank values don't count; only NVIDIA ⇒ nothing.
        assert_eq!(
            effective_va_device(Some(" "), None, &nodes).unwrap().origin,
            DeviceOrigin::Auto
        );
        assert_eq!(
            effective_va_device(None, None, &[node(128, Some(VENDOR_NVIDIA))]),
            None
        );
        // AMD counts too; an unknown configured node has no vendor.
        let amd = effective_va_device(None, None, &[node(128, Some(VENDOR_AMD))]).unwrap();
        assert_eq!(amd.vendor, Some(VENDOR_AMD));
        let unknown = effective_va_device(Some("/dev/dri/renderD200"), None, &nodes).unwrap();
        assert_eq!(unknown.vendor, None);
    }

    /// The plan with the chosen node's default driver (no driver files).
    fn plan_with(
        choice: Option<&VaChoice>,
        nodes: &[RenderNode],
        for_gui: bool,
        vars: &[(&str, &str)],
    ) -> GpuEnvPlan {
        plan_on(choice, nodes, &[], for_gui, vars)
    }

    /// [`plan_with`] on a machine whose DRM cards are `cards`.
    fn plan_on(
        choice: Option<&VaChoice>,
        nodes: &[RenderNode],
        cards: &[DrmCard],
        for_gui: bool,
        vars: &[(&str, &str)],
    ) -> GpuEnvPlan {
        let driver = choice
            .and_then(|c| node_for(&c.device, nodes))
            .and_then(|n| libva_driver_for(n.vendor?, n.device_id, &VaDrivers::default()));
        plan_inputs(choice, nodes, cards, for_gui, driver, vars)
    }

    /// The CLI's plan with `driver` for the chosen node.
    fn plan_for(
        choice: Option<&VaChoice>,
        nodes: &[RenderNode],
        driver: Option<&str>,
        vars: &[(&str, &str)],
    ) -> GpuEnvPlan {
        plan_inputs(choice, nodes, &[], false, driver, vars)
    }

    fn plan_inputs(
        choice: Option<&VaChoice>,
        nodes: &[RenderNode],
        cards: &[DrmCard],
        for_gui: bool,
        va_driver: Option<&str>,
        vars: &[(&str, &str)],
    ) -> GpuEnvPlan {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let env = move |key: &str| vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        plan_gpu_env(&GpuEnvInputs {
            choice,
            nodes,
            for_gui,
            env: &env,
            mesa_egl_vendor: Some(
                "/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json".into(),
            ),
            vulkan_icd: Some("/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json".into()),
            va_driver,
            appdir: None,
            access: &[],
            cards,
        })
    }

    #[test]
    fn gstreamer_keeps_its_own_registry_and_no_effect_plugins() {
        let env_of = |vars: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                vars.iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let plan = plan_gst_env(&env_of(&[
            ("XDG_CACHE_HOME", "/home/me/.cache"),
            ("LV2_PATH", "/home/me/.lv2"),
        ]));
        let registry = plan.changes.iter().find(|c| c.key == GST_REGISTRY).unwrap();
        assert_eq!(
            registry.value,
            format!(
                "/home/me/.cache/qrec/gstreamer-registry-{}.bin",
                std::env::consts::ARCH
            )
        );
        let lv2 = plan.changes.iter().find(|c| c.key == "LV2_PATH").unwrap();
        assert_eq!(
            (lv2.value.as_str(), lv2.previous.as_deref()),
            ("", Some("/home/me/.lv2"))
        );
        // Unset paths are emptied too (their defaults would be scanned).
        assert!(
            plan.changes
                .iter()
                .any(|c| c.key == "FREI0R_PATH" && c.value.is_empty())
        );

        // A registry the user chose and already-empty paths are left alone;
        // HOME stands in for XDG_CACHE_HOME.
        let plan = plan_gst_env(&env_of(&[
            ("GST_REGISTRY_1_0", "/tmp/mine.bin"),
            ("LV2_PATH", ""),
            ("LADSPA_PATH", ""),
            ("FREI0R_PATH", ""),
        ]));
        assert!(plan.changes.is_empty(), "{plan:?}");
        let plan = plan_gst_env(&env_of(&[("HOME", "/home/me")]));
        assert!(plan.changes[0].value.starts_with("/home/me/.cache/qrec/"));
        let plan = plan_gst_env(&env_of(&[]));
        assert!(plan.changes.iter().all(|c| c.key != GST_REGISTRY));
        assert!(plan.notes[0].contains("shared registry"));
    }

    #[test]
    fn libva_driver_follows_the_chosen_vendor() {
        let nodes = [
            node(128, Some(VENDOR_NVIDIA)),
            node(129, Some(VENDOR_INTEL)),
        ];
        let intel = effective_va_device(None, None, &nodes).unwrap();
        // The CLI pins Vulkan too here (NVIDIA is present): only libva's
        // change counts.
        let libva = |plan: &GpuEnvPlan| -> Vec<EnvChange> {
            plan.changes
                .iter()
                .filter(|c| c.key == LIBVA_DRIVER_NAME)
                .cloned()
                .collect()
        };

        let plan = plan_with(Some(&intel), &nodes, false, &[]);
        assert_eq!(
            libva(&plan),
            vec![EnvChange {
                key: LIBVA_DRIVER_NAME.into(),
                value: "iHD".into(),
                previous: None
            }]
        );

        // An inherited mismatch is overridden and noted; a fitting value is kept.
        let plan = plan_with(
            Some(&intel),
            &nodes,
            false,
            &[(LIBVA_DRIVER_NAME, "nvidia")],
        );
        assert_eq!(libva(&plan)[0].previous.as_deref(), Some("nvidia"));
        assert!(plan.notes[0].contains("overriding inherited LIBVA_DRIVER_NAME=nvidia"));
        assert!(
            libva(&plan_with(
                Some(&intel),
                &nodes,
                false,
                &[(LIBVA_DRIVER_NAME, "iHD")]
            ))
            .is_empty()
        );
        assert!(
            libva(&plan_with(
                Some(&intel),
                &nodes,
                false,
                &[(LIBVA_DRIVER_NAME, "i965")]
            ))
            .is_empty()
        );

        let amd_nodes = [node(128, Some(VENDOR_AMD))];
        let amd = effective_va_device(None, None, &amd_nodes).unwrap();
        assert_eq!(
            plan_with(Some(&amd), &amd_nodes, false, &[]).changes[0].value,
            "radeonsi"
        );

        // Explicit NVIDIA: untouched (the GUI's own renderer variable aside).
        let nvidia = effective_va_device(None, Some("/dev/dri/renderD128"), &nodes).unwrap();
        let plan = plan_with(
            Some(&nvidia),
            &nodes,
            true,
            &[(LIBVA_DRIVER_NAME, "nvidia")],
        );
        assert!(
            plan.changes.iter().all(|c| c.key == GDK_DISABLE),
            "{plan:?}"
        );
        assert!(plan.notes[0].contains("configured explicitly"));

        // No usable node: untouched.
        let plan = plan_with(None, &[node(128, Some(VENDOR_NVIDIA))], false, &[]);
        assert!(plan.changes.is_empty());
    }

    /// A child that opens a node (a probe, the h264_vaapi check) gets the
    /// driver `main()` pinned when it fits the node's vendor, legacy ones
    /// included (the rule above), so the child and the host share one
    /// GStreamer registry state; otherwise the node's. Nothing for NVIDIA.
    #[test]
    fn child_processes_keep_a_fitting_libva_driver() {
        let tmp = tempfile::tempdir().unwrap();
        let only_i965 = fake_drivers(tmp.path(), &["i965"]);
        let none = VaDrivers::default();
        let haswell = RenderNode {
            device_id: Some(0x0416),
            ..node(128, Some(VENDOR_INTEL))
        };
        for (inherited, gpu, drivers, set) in [
            (
                Some("i965"),
                node(128, Some(VENDOR_INTEL)),
                &none,
                Some("i965"),
            ),
            (
                Some("iHD"),
                node(128, Some(VENDOR_INTEL)),
                &none,
                Some("iHD"),
            ),
            (Some("iHD"), haswell.clone(), &none, Some("iHD")),
            (
                Some("r600"),
                node(128, Some(VENDOR_AMD)),
                &none,
                Some("r600"),
            ),
            (
                Some("radeonsi"),
                node(128, Some(VENDOR_AMD)),
                &none,
                Some("radeonsi"),
            ),
            (None, node(128, Some(VENDOR_INTEL)), &none, Some("iHD")),
            (
                None,
                node(128, Some(VENDOR_INTEL)),
                &only_i965,
                Some("i965"),
            ),
            (None, haswell, &none, Some("i965")),
            (Some(""), node(128, Some(VENDOR_INTEL)), &none, Some("iHD")),
            (
                Some("radeonsi"),
                node(128, Some(VENDOR_INTEL)),
                &none,
                Some("iHD"),
            ),
            (
                Some("i965"),
                node(128, Some(VENDOR_AMD)),
                &none,
                Some("radeonsi"),
            ),
            (None, node(128, Some(VENDOR_AMD)), &none, Some("radeonsi")),
            (Some("nvidia"), node(128, Some(VENDOR_NVIDIA)), &none, None),
            (None, node(128, Some(VENDOR_NVIDIA)), &none, None),
            (None, node(128, None), &none, None),
        ] {
            assert_eq!(
                child_libva_driver(&gpu, inherited, drivers).as_deref(),
                set,
                "{inherited:?} on {gpu:?}"
            );
        }
    }

    /// GUI H-3: the window renders with GSK GL (`GDK_DISABLE=vulkan`) unless
    /// the user chose GTK's renderer; then both variables are left alone and
    /// a note says so (`qrec doctor` prints it).
    #[test]
    fn the_gui_disables_vulkan_unless_the_user_chose_a_renderer() {
        let intel_only = [node(129, Some(VENDOR_INTEL))];
        let intel = effective_va_device(None, None, &intel_only).unwrap();
        let gdk = |plan: &GpuEnvPlan| -> Vec<(String, String)> {
            plan.changes
                .iter()
                .filter(|c| c.key == GDK_DISABLE || c.key == GSK_RENDERER)
                .map(|c| (c.key.clone(), c.value.clone()))
                .collect()
        };
        let plan = plan_with(Some(&intel), &intel_only, true, &[]);
        assert_eq!(gdk(&plan), [(GDK_DISABLE.to_owned(), "vulkan".to_owned())]);
        assert!(plan.notes.is_empty(), "{plan:?}");
        // Also without any VA node.
        let plan = plan_with(None, &[], true, &[]);
        assert_eq!(gdk(&plan), [(GDK_DISABLE.to_owned(), "vulkan".to_owned())]);
        // Not for the CLI and hosts, which draw nothing.
        assert!(gdk(&plan_with(Some(&intel), &intel_only, false, &[])).is_empty());

        for (key, value) in [(GDK_DISABLE, "gl"), (GSK_RENDERER, "cairo")] {
            for for_gui in [true, false] {
                let plan = plan_with(Some(&intel), &intel_only, for_gui, &[(key, value)]);
                assert!(gdk(&plan).is_empty(), "{key}: {plan:?}");
                let note = plan.notes.last().expect("a note");
                assert!(
                    note.starts_with(&format!("{key}={value} set by the user")),
                    "{note}"
                );
            }
        }
        let plan = plan_with(
            Some(&intel),
            &intel_only,
            true,
            &[(GDK_DISABLE, "vulkan,dmabuf"), (GSK_RENDERER, "ngl")],
        );
        assert!(gdk(&plan).is_empty());
        assert!(
            plan.notes[0].starts_with("GDK_DISABLE=vulkan,dmabuf and GSK_RENDERER=ngl"),
            "{plan:?}"
        );
        // An empty value counts as unset.
        let plan = plan_with(Some(&intel), &intel_only, true, &[(GSK_RENDERER, "")]);
        assert_eq!(gdk(&plan).len(), 1);
    }

    /// With an NVIDIA device next to the chosen Intel or AMD node, every
    /// process points Vulkan at the chosen vendor's driver: the window, and
    /// the CLI, which starts the headless host. EGL is the window's. A pin
    /// that already names that driver (the headless host inherits the
    /// CLI's) stays, noted; the user's own values stay too. Here sysfs says
    /// nothing of the cards, so nothing shows NVIDIA driving a screen
    /// ([`nothing_is_pinned_away_from_nvidia_while_it_drives_a_screen`]).
    #[test]
    fn every_process_pins_vulkan_away_from_nvidia_and_the_window_egl() {
        let nodes = [
            node(128, Some(VENDOR_NVIDIA)),
            node(129, Some(VENDOR_INTEL)),
        ];
        let intel = effective_va_device(None, None, &nodes).unwrap();
        let keys = |plan: &GpuEnvPlan| -> Vec<String> {
            plan.changes.iter().map(|c| c.key.clone()).collect()
        };
        let icd = "/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json";

        let plan = plan_with(Some(&intel), &nodes, true, &[]);
        assert_eq!(
            keys(&plan),
            [
                LIBVA_DRIVER_NAME,
                EGL_VENDOR_FILES,
                VK_DRIVER_FILES,
                VK_ICD_FILENAMES,
                GDK_DISABLE
            ]
        );
        assert!(plan.changes[1].value.ends_with("50_mesa.json"));
        assert_eq!(
            (
                plan.changes[2].value.as_str(),
                plan.changes[3].value.as_str()
            ),
            (icd, icd)
        );

        // The CLI: Vulkan too, never EGL.
        let plan = plan_with(Some(&intel), &nodes, false, &[]);
        assert_eq!(
            keys(&plan),
            [LIBVA_DRIVER_NAME, VK_DRIVER_FILES, VK_ICD_FILENAMES]
        );
        assert!(
            plan.changes[1..]
                .iter()
                .all(|c| c.value == icd && c.previous.is_none()),
            "{plan:?}"
        );
        assert!(plan.notes.is_empty(), "{plan:?}");

        // Not without an NVIDIA device, nor when NVIDIA is the chosen node.
        let intel_only = [node(129, Some(VENDOR_INTEL))];
        assert_eq!(
            keys(&plan_with(Some(&intel), &intel_only, true, &[])),
            [LIBVA_DRIVER_NAME, GDK_DISABLE]
        );
        assert_eq!(
            keys(&plan_with(Some(&intel), &intel_only, false, &[])),
            [LIBVA_DRIVER_NAME]
        );
        let nvidia = effective_va_device(None, Some("/dev/dri/renderD128"), &nodes).unwrap();
        assert!(keys(&plan_with(Some(&nvidia), &nodes, false, &[])).is_empty());

        // An inherited pin that already names the driver stays, noted; the
        // window still pins EGL.
        let already = format!(
            "VK_DRIVER_FILES and VK_ICD_FILENAMES already name the chosen GPU's Vulkan driver \
             ({icd})"
        );
        let pin = [(VK_DRIVER_FILES, icd), (VK_ICD_FILENAMES, icd)];
        let plan = plan_with(Some(&intel), &nodes, false, &pin);
        assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME]);
        assert_eq!(plan.notes, [already.as_str()]);
        let plan = plan_with(Some(&intel), &nodes, true, &pin);
        assert_eq!(
            keys(&plan),
            [LIBVA_DRIVER_NAME, EGL_VENDOR_FILES, GDK_DISABLE]
        );
        assert_eq!(plan.notes, [already.as_str()]);
        // The headless host the CLI starts inherits its libva driver as
        // well: nothing to change.
        let host = [
            (LIBVA_DRIVER_NAME, "iHD"),
            (VK_DRIVER_FILES, icd),
            (VK_ICD_FILENAMES, icd),
        ];
        let plan = plan_with(Some(&intel), &nodes, false, &host);
        assert!(plan.changes.is_empty(), "{plan:?}");
        assert_eq!(plan.notes, [already.as_str()]);

        // Never over the user's values: their own drivers, or the chosen one
        // in a single variable.
        let plan = plan_with(
            Some(&intel),
            &nodes,
            true,
            &[
                (EGL_VENDOR_FILES, "/mine.json"),
                (VK_ICD_FILENAMES, "/vk.json"),
            ],
        );
        assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME, GDK_DISABLE]);
        assert_eq!(plan.notes.len(), 2);
        // The note names what the user set.
        for (key, value) in [(VK_ICD_FILENAMES, "/vk.json"), (VK_DRIVER_FILES, icd)] {
            let plan = plan_with(Some(&intel), &nodes, false, &[(key, value)]);
            assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME], "{key}");
            assert_eq!(
                plan.notes,
                [format!("{key} is set by the user; left alone")],
                "{key}"
            );
        }
        let both = [
            (VK_DRIVER_FILES, "/vk.json"),
            (VK_ICD_FILENAMES, "/vk.json"),
        ];
        let plan = plan_with(Some(&intel), &nodes, false, &both);
        assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME]);
        assert_eq!(
            plan.notes,
            ["VK_DRIVER_FILES and VK_ICD_FILENAMES are set by the user; left alone"]
        );
    }

    /// While an NVIDIA card drives a screen, no process pins EGL or Vulkan
    /// away from NVIDIA (A§8.10): the window sets `LIBVA_DRIVER_NAME` and
    /// `GDK_DISABLE` alone, the CLI `LIBVA_DRIVER_NAME` alone, and a note
    /// says why. The user's values stay, noted as before, and so does an
    /// inherited pin of the chosen driver. Without that evidence (this dev
    /// box: NVIDIA's offload GPU drives nothing) the pins hold.
    #[test]
    fn nothing_is_pinned_away_from_nvidia_while_it_drives_a_screen() {
        let nodes = [
            node(128, Some(VENDOR_NVIDIA)),
            node(129, Some(VENDOR_INTEL)),
        ];
        let intel = effective_va_device(None, None, &nodes).unwrap();
        let keys = |plan: &GpuEnvPlan| -> Vec<String> {
            plan.changes.iter().map(|c| c.key.clone()).collect()
        };
        let igpu = drm_card("card1", Some(VENDOR_INTEL), Some(false), &[]);
        let desktop = [
            drm_card("card0", Some(VENDOR_NVIDIA), Some(true), &["DP-1"]),
            igpu.clone(),
        ];
        let window = plan_on(Some(&intel), &nodes, &desktop, true, &[]);
        assert_eq!(keys(&window), [LIBVA_DRIVER_NAME, GDK_DISABLE]);
        assert_eq!(
            window.notes,
            [
                "NVIDIA drives a screen (card0: DP-1 connected): EGL and Vulkan aren't pinned \
                 away from it"
            ]
        );
        let cli = plan_on(Some(&intel), &nodes, &desktop, false, &[]);
        assert_eq!(keys(&cli), [LIBVA_DRIVER_NAME]);
        assert_eq!(
            cli.notes,
            ["NVIDIA drives a screen (card0: DP-1 connected): Vulkan isn't pinned away from it"]
        );
        // The boot VGA device, with no connector listed (nvidia-drm
        // without modesetting).
        let kms_off = [
            drm_card("card0", Some(VENDOR_NVIDIA), Some(true), &[]),
            igpu,
        ];
        let window = plan_on(Some(&intel), &nodes, &kms_off, true, &[]);
        assert_eq!(keys(&window), [LIBVA_DRIVER_NAME, GDK_DISABLE]);
        assert_eq!(
            window.notes,
            [
                "NVIDIA drives a screen (card0 is the boot VGA device): EGL and Vulkan aren't \
                 pinned away from it"
            ]
        );

        // The user's values stay, noted as before; the note says what is
        // left for NVIDIA's screen.
        let plan = plan_on(
            Some(&intel),
            &nodes,
            &desktop,
            true,
            &[(EGL_VENDOR_FILES, "/mine.json")],
        );
        assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME, GDK_DISABLE]);
        assert_eq!(
            plan.notes,
            [
                "__EGL_VENDOR_LIBRARY_FILENAMES is set by the user; left alone",
                "NVIDIA drives a screen (card0: DP-1 connected): Vulkan isn't pinned away from it",
            ]
        );
        let plan = plan_on(
            Some(&intel),
            &nodes,
            &desktop,
            false,
            &[(VK_ICD_FILENAMES, "/vk.json")],
        );
        assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME]);
        assert_eq!(
            plan.notes,
            ["VK_ICD_FILENAMES is set by the user; left alone"]
        );
        // An inherited pin of the chosen driver stays, as anywhere (a
        // parent Qrec set it before NVIDIA drove a screen).
        let icd = "/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json";
        let pin = [(VK_DRIVER_FILES, icd), (VK_ICD_FILENAMES, icd)];
        let plan = plan_on(Some(&intel), &nodes, &desktop, false, &pin);
        assert_eq!(keys(&plan), [LIBVA_DRIVER_NAME]);
        assert_eq!(
            plan.notes,
            [format!(
                "VK_DRIVER_FILES and VK_ICD_FILENAMES already name the chosen GPU's Vulkan \
                 driver ({icd})"
            )]
        );

        // No evidence, the pins hold: this dev box (NVIDIA's offload GPU,
        // no `boot_vga`, nothing connected), and cards sysfs didn't list.
        let dev_box = [
            drm_card("card0", Some(VENDOR_NVIDIA), None, &[]),
            drm_card("card1", Some(VENDOR_INTEL), Some(true), &["eDP-1"]),
        ];
        for cards in [&dev_box[..], &[][..]] {
            let window = plan_on(Some(&intel), &nodes, cards, true, &[]);
            assert_eq!(
                keys(&window),
                [
                    LIBVA_DRIVER_NAME,
                    EGL_VENDOR_FILES,
                    VK_DRIVER_FILES,
                    VK_ICD_FILENAMES,
                    GDK_DISABLE
                ],
                "{cards:?}"
            );
            assert!(window.notes.is_empty(), "{window:?}");
            let cli = plan_on(Some(&intel), &nodes, cards, false, &[]);
            assert_eq!(
                keys(&cli),
                [LIBVA_DRIVER_NAME, VK_DRIVER_FILES, VK_ICD_FILENAMES]
            );
        }
        // NVIDIA chosen by the user: nothing to pin, nothing more to say.
        let nvidia = effective_va_device(None, Some("/dev/dri/renderD128"), &nodes).unwrap();
        let plan = plan_on(Some(&nvidia), &nodes, &desktop, false, &[]);
        assert!(plan.changes.is_empty(), "{plan:?}");
        assert_eq!(plan.notes.len(), 1, "{plan:?}");
        assert!(plan.notes[0].contains("configured explicitly"), "{plan:?}");
    }

    /// A card of a fake sysfs as [`scan_cards`] and [`scan_render_nodes`]
    /// read it, with the render node whose `device` link leads to the same
    /// PCI device: "card1 = renderD128 (0000:00:02.0): Intel, boot_vga 1,
    /// connected: eDP-1".
    fn card_line(class: &Path, card: &DrmCard, nodes: &[RenderNode]) -> String {
        let pci = |name: &str| fs::canonicalize(class.join(name).join("device")).ok();
        let device = pci(&card.name);
        let node = nodes
            .iter()
            .map(|n| n.path.rsplit('/').next().unwrap_or_default())
            .find(|name| device.is_some() && pci(name) == device)
            .unwrap_or("no render node");
        let address = device
            .as_deref()
            .and_then(Path::file_name)
            .map_or("?".into(), |name| name.to_string_lossy());
        let boot_vga = match card.boot_vga {
            Some(true) => "1",
            Some(false) => "0",
            None => "-",
        };
        let connected = if card.connected.is_empty() {
            "-".to_owned()
        } else {
            card.connected.join(", ")
        };
        format!(
            "{} = {node} ({address}): {}, boot_vga {boot_vga}, connected: {connected}",
            card.name,
            card.vendor
                .map_or_else(|| "vendor ?".to_owned(), vendor_name)
        )
    }

    /// The pins of each machine, from its sysfs laid out as the kernel
    /// does: the window's and the CLI's startup report (A§8.10). While an
    /// NVIDIA card drives a screen (a connector of its connected, or the
    /// boot VGA device) nothing is pinned away from NVIDIA, in the AppImage
    /// too; otherwise, and whenever sysfs doesn't tell, the pins hold.
    /// `LIBVA_DRIVER_NAME` and `GDK_DISABLE` follow their own rules.
    #[test]
    fn pins_by_machine() {
        use std::fmt::Write as _;
        struct Machine {
            name: &'static str,
            gpus: &'static [Gpu],
            /// sysfs has no `class/drm` (a sandbox hides it).
            hidden: bool,
            /// Runs from the AppImage, whose start (sharun) set its lists.
            appimage: bool,
        }
        const fn machine(name: &'static str, gpus: &'static [Gpu]) -> Machine {
            Machine {
                name,
                gpus,
                hidden: false,
                appimage: false,
            }
        }
        const NVIDIA: Gpu = Gpu {
            pci: "pci0000:00/0000:00:01.0/0000:01:00.0",
            ids: ["0x10de", "0x2684", "0x030000"],
            boot_vga: "1",
            driver: "nvidia",
            card: 0,
            render: 128,
            connectors: &[
                ("DP-1", "connected"),
                ("DP-2", "disconnected"),
                ("HDMI-A-1", "disconnected"),
            ],
        };
        const IGPU: Gpu = Gpu {
            pci: "pci0000:00/0000:00:02.0",
            ids: ["0x8086", "0xa780", "0x030000"],
            boot_vga: "0",
            driver: "i915",
            card: 1,
            render: 129,
            connectors: &[("DP-3", "disconnected"), ("HDMI-A-2", "disconnected")],
        };
        // An AMD laptop's iGPU and its NVIDIA GPU (VGA class here).
        const AMD_LAPTOP: Gpu = Gpu {
            pci: "pci0000:00/0000:00:08.1/0000:05:00.0",
            ids: ["0x1002", "0x1681", "0x030000"],
            boot_vga: "1",
            driver: "amdgpu",
            card: 1,
            render: 128,
            connectors: &[("DP-1", "disconnected"), ("eDP-1", "connected")],
        };
        const OFFLOAD: Gpu = Gpu {
            pci: "pci0000:00/0000:00:01.1/0000:01:00.0",
            ids: ["0x10de", "0x28e0", "0x030000"],
            boot_vga: "0",
            driver: "nvidia",
            card: 0,
            render: 129,
            connectors: &[("HDMI-A-1", "disconnected")],
        };
        let machines = [
            machine("this dev box: Intel laptop, NVIDIA offload GPU", &DEV_BOX),
            machine(
                "PRIME offload laptop: AMD iGPU, NVIDIA GPU",
                &[AMD_LAPTOP, OFFLOAD],
            ),
            machine(
                "reverse PRIME: that laptop with a monitor on NVIDIA's HDMI port",
                &[
                    AMD_LAPTOP,
                    Gpu {
                        connectors: &[("HDMI-A-1", "connected")],
                        ..OFFLOAD
                    },
                ],
            ),
            machine(
                "NVIDIA connector of unknown status (a laptop)",
                &[
                    AMD_LAPTOP,
                    Gpu {
                        connectors: &[("HDMI-A-1", "unknown")],
                        ..OFFLOAD
                    },
                ],
            ),
            machine(
                "NVIDIA-primary desktop, the Intel iGPU on for VA-API",
                &[NVIDIA, IGPU],
            ),
            machine(
                "that desktop, nvidia-drm without modesetting (X11): no connector listed",
                &[
                    Gpu {
                        connectors: &[],
                        ..NVIDIA
                    },
                    IGPU,
                ],
            ),
            machine(
                "that desktop, boot_vga and the connectors unreadable (an LSM)",
                &[
                    Gpu {
                        boot_vga: "?",
                        connectors: &[("DP-1", "?"), ("HDMI-A-1", "?")],
                        ..NVIDIA
                    },
                    Gpu {
                        boot_vga: "?",
                        connectors: &[("HDMI-A-2", "?")],
                        ..IGPU
                    },
                ],
            ),
            Machine {
                hidden: true,
                ..machine(
                    "that desktop, no /sys/class/drm (a sandbox)",
                    &[NVIDIA, IGPU],
                )
            },
            machine("NVIDIA alone", &[NVIDIA]),
            machine(
                "a VM: virtio-gpu",
                &[Gpu {
                    pci: "pci0000:00/0000:00:01.0",
                    ids: ["0x1af4", "0x1050", "0x030000"],
                    boot_vga: "1",
                    driver: "virtio-pci",
                    card: 0,
                    render: 128,
                    connectors: &[("Virtual-1", "connected")],
                }],
            ),
            Machine {
                appimage: true,
                ..machine("the AppImage on this dev box", &DEV_BOX)
            },
            Machine {
                appimage: true,
                ..machine(
                    "the AppImage on the NVIDIA-primary desktop",
                    &[NVIDIA, IGPU],
                )
            },
        ];
        let mut out = String::new();
        for machine in machines {
            let tmp = tempfile::tempdir().unwrap();
            let mut class = fake_drm(tmp.path(), machine.gpus);
            if machine.hidden {
                class = tmp.path().join("missing");
            }
            let nodes = scan_render_nodes(&class, Path::new("/dev/dri"));
            let cards = scan_cards(&class);
            let choice = effective_va_device(None, None, &nodes);
            let va_driver = choice
                .as_ref()
                .and_then(|c| node_for(&c.device, &nodes))
                .and_then(|n| libva_driver_for(n.vendor?, n.device_id, &VaDrivers::default()));
            let icd = match choice.as_ref().and_then(|c| c.vendor) {
                Some(VENDOR_AMD) => "radeon_icd",
                _ => "intel_icd",
            };
            // The bundle's Mesa manifests are Arch's, named without the
            // architecture; NixOS's and Fedora's carry it.
            let arch = if machine.appimage { "" } else { ".x86_64" };
            let (share, appdir, vars) = if machine.appimage {
                let share = format!("{APPDIR}/share");
                let sharun = vec![
                    (
                        EGL_VENDOR_FILES,
                        format!(
                            "/usr/share/glvnd/egl_vendor.d/10_nvidia.json:{share}/glvnd/egl_vendor.d/50_mesa.json"
                        ),
                    ),
                    (
                        VK_DRIVER_FILES,
                        format!("{share}/vulkan/icd.d:/usr/share/vulkan/icd.d/nvidia_icd.json"),
                    ),
                ];
                (share, Some(APPDIR), sharun)
            } else {
                ("/usr/share".to_owned(), None, Vec::new())
            };
            let env = |key: &str| vars.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
            let access = opens(&nodes, None);
            let _ = writeln!(out, "=== {}", machine.name);
            if cards.is_empty() {
                let _ = writeln!(out, "no card in sysfs");
            }
            for card in &cards {
                let _ = writeln!(out, "{}", card_line(&class, card, &nodes));
            }
            for (key, value) in &vars {
                let _ = writeln!(out, "inherits {key}={value}");
            }
            for (process, for_gui) in [("window", true), ("CLI", false)] {
                let plan = plan_gpu_env(&GpuEnvInputs {
                    choice: choice.as_ref(),
                    nodes: &nodes,
                    for_gui,
                    env: &env,
                    mesa_egl_vendor: Some(format!("{share}/glvnd/egl_vendor.d/50_mesa.json")),
                    vulkan_icd: Some(format!("{share}/vulkan/icd.d/{icd}{arch}.json")),
                    va_driver,
                    appdir,
                    access: &access,
                    cards: &cards,
                });
                let report = GpuReport {
                    nodes: Vec::new(),
                    choice: None,
                    changes: plan.changes,
                    notes: plan.notes,
                    applied: true,
                };
                let _ = writeln!(out, "{process}:");
                for line in report.lines() {
                    let _ = writeln!(out, "  {line}");
                }
            }
            out.push('\n');
        }
        insta::assert_snapshot!("pins_by_machine", out);
    }

    #[test]
    fn finds_graphics_manifests() {
        let tmp = tempfile::tempdir().unwrap();
        let share = tmp.path().join("share");
        fs::create_dir_all(share.join("glvnd/egl_vendor.d")).unwrap();
        fs::create_dir_all(share.join("vulkan/icd.d")).unwrap();
        for name in ["10_nvidia.json", "50_mesa.json"] {
            fs::write(share.join("glvnd/egl_vendor.d").join(name), "{}").unwrap();
        }
        for name in [
            "intel_hasvk_icd.x86_64.json",
            "intel_icd.x86_64.json",
            "nvidia_icd.json",
            "radeon_icd.x86_64.json",
        ] {
            fs::write(share.join("vulkan/icd.d").join(name), "{}").unwrap();
        }
        let dirs = vec![tmp.path().join("empty"), share.clone()];
        assert_eq!(
            find_mesa_egl_vendor(&dirs).unwrap(),
            share
                .join("glvnd/egl_vendor.d/50_mesa.json")
                .to_string_lossy()
        );
        assert!(
            find_vulkan_icd(&dirs, VENDOR_INTEL, "x86_64")
                .unwrap()
                .ends_with("/intel_icd.x86_64.json")
        );
        assert!(
            find_vulkan_icd(&dirs, VENDOR_AMD, "x86_64")
                .unwrap()
                .ends_with("/radeon_icd.x86_64.json")
        );
        assert_eq!(find_vulkan_icd(&dirs, VENDOR_NVIDIA, "x86_64"), None);

        let dirs = graphics_data_dirs(Some("/a:relative:/b"), None);
        assert_eq!(
            dirs,
            ["/run/opengl-driver/share", "/a", "/b", "/etc"].map(PathBuf::from)
        );
        assert!(graphics_data_dirs(None, None).contains(&PathBuf::from("/usr/share")));
    }

    /// Inside an AppImage its own manifests come first, before NixOS's
    /// driver dir and any host dir `XDG_DATA_DIRS` names before the
    /// bundle's (each dir counts once): the host's Mesa never loads among
    /// the bundled libraries. On the NixOS dev box `/run/opengl-driver`
    /// holds a Mesa manifest, which the bundle's beats.
    #[test]
    fn an_appimage_finds_its_own_manifests_first() {
        let tmp = tempfile::tempdir().unwrap();
        let appdir = tmp.path().join("appimage_extracted_qrec1234");
        let bundle = appdir.join("share");
        let host = tmp.path().join("host/share");
        for share in [&bundle, &host] {
            fs::create_dir_all(share.join("glvnd/egl_vendor.d")).unwrap();
            fs::create_dir_all(share.join("vulkan/icd.d")).unwrap();
            fs::write(share.join("glvnd/egl_vendor.d/50_mesa.json"), "{}").unwrap();
            fs::write(share.join("vulkan/icd.d/intel_icd.x86_64.json"), "{}").unwrap();
        }
        let appdir = appdir.to_string_lossy().into_owned();
        let xdg = format!("{}:{}:/usr/share:/etc", host.display(), bundle.display());
        let dirs = graphics_data_dirs(Some(&xdg), Some(&appdir));
        assert_eq!(
            dirs,
            [
                bundle.clone(),
                PathBuf::from("/run/opengl-driver/share"),
                host.clone(),
                PathBuf::from("/usr/share"),
                PathBuf::from("/etc"),
            ]
        );
        assert_eq!(
            find_mesa_egl_vendor(&dirs).unwrap(),
            bundle
                .join("glvnd/egl_vendor.d/50_mesa.json")
                .to_string_lossy()
        );
        assert_eq!(
            find_vulkan_icd(&dirs, VENDOR_INTEL, "x86_64").unwrap(),
            bundle
                .join("vulkan/icd.d/intel_icd.x86_64.json")
                .to_string_lossy()
        );
        // Without an AppImage, NixOS's comes first, as before.
        assert_eq!(
            graphics_data_dirs(Some(&xdg), None)[0],
            PathBuf::from("/run/opengl-driver/share")
        );
    }

    /// `<root>/<dir>/vulkan/icd.d/<name>` holding `text`.
    fn write_manifest(root: &Path, dir: &str, name: &str, text: &str) {
        let icd_dir = root.join(dir).join("vulkan/icd.d");
        fs::create_dir_all(&icd_dir).unwrap();
        fs::write(icd_dir.join(name), text).unwrap();
    }

    /// A Vulkan driver manifest as Mesa writes it, with `library_arch`
    /// when given.
    fn icd_json(library_path: &str, library_arch: Option<&str>) -> String {
        let mut icd = serde_json::json!({
            "api_version": "1.4.318",
            "library_path": library_path,
        });
        if let Some(bits) = library_arch {
            icd["library_arch"] = bits.into();
        }
        serde_json::json!({ "ICD": icd, "file_format_version": "1.0.1" }).to_string()
    }

    /// An ELF file's first 20 bytes: its class (1: 32-bit, 2: 64-bit),
    /// byte order (1: little-endian, 2: big-endian) and machine.
    fn elf_head(class: u8, data: u8, machine: u16) -> [u8; 20] {
        let mut head = [0u8; 20];
        head[..4].copy_from_slice(b"\x7fELF");
        head[4] = class;
        head[5] = data;
        head[6] = 1; // EI_VERSION
        let machine = match data {
            2 => machine.to_be_bytes(),
            _ => machine.to_le_bytes(),
        };
        head[18..].copy_from_slice(&machine);
        head
    }

    /// The Vulkan pin names the manifest for this build's architecture.
    /// Fedora installs Mesa's per-architecture manifests side by side, and
    /// `intel_icd.i686.json` sorts first; NixOS keeps the 32-bit ones in
    /// a dir of their own, which `XDG_DATA_DIRS` may list first; Debian,
    /// Ubuntu and Arch install one neutral manifest that names its library
    /// by a bare name. A neutral manifest that names a path is told apart
    /// by its `library_arch`, else by the library's ELF header.
    #[test]
    fn picks_the_manifest_for_this_architecture() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for (prefix, library) in [
            ("intel_icd", "libvulkan_intel.so"),
            ("intel_hasvk_icd", "libvulkan_intel_hasvk.so"),
            ("radeon_icd", "libvulkan_radeon.so"),
        ] {
            for (cpu, lib, bits) in [("i686", "lib", "32"), ("x86_64", "lib64", "64")] {
                let path = format!("/usr/{lib}/{library}");
                let name = format!("{prefix}.{cpu}.json");
                write_manifest(root, "fedora", &name, &icd_json(&path, Some(bits)));
            }
        }
        let bare = icd_json("libvulkan_intel.so", None);
        write_manifest(root, "debian", "intel_icd.json", &bare);
        for (dir, name, path, bits) in [
            (
                "nix32",
                "intel_icd.i686.json",
                "/nix/store/0-mesa-i686/lib",
                "32",
            ),
            (
                "nix64",
                "intel_icd.x86_64.json",
                "/nix/store/0-mesa/lib",
                "64",
            ),
            ("arch32", "intel_icd.json", "/opt/mesa32/lib", "32"),
            ("arch64", "intel_icd.json", "/opt/mesa/lib", "64"),
        ] {
            let path = format!("{path}/libvulkan_intel.so");
            write_manifest(root, dir, name, &icd_json(&path, Some(bits)));
        }
        // No library_arch: the library's header says. An absolute path to
        // an i386 one, a relative path (from the manifest's dir) to an
        // x86-64 one.
        let lib32 = root.join("lib32/libvulkan_intel.so");
        fs::create_dir_all(lib32.parent().unwrap()).unwrap();
        fs::write(&lib32, elf_head(1, 1, 3)).unwrap();
        let absolute = icd_json(&lib32.to_string_lossy(), None);
        write_manifest(root, "paths32", "intel_icd.json", &absolute);
        let lib64 = root.join("paths64/lib64/libvulkan_intel.so");
        fs::create_dir_all(lib64.parent().unwrap()).unwrap();
        fs::write(&lib64, elf_head(2, 1, 62)).unwrap();
        let relative = icd_json("../../lib64/libvulkan_intel.so", None);
        write_manifest(root, "paths64", "intel_icd.json", &relative);
        let hasvk = icd_json("/usr/lib64/libvulkan_intel_hasvk.so", Some("64"));
        write_manifest(root, "hasvk_only", "intel_hasvk_icd.x86_64.json", &hasvk);

        let find = |dirs: &[&str], vendor: u16, arch: &str| {
            let dirs: Vec<PathBuf> = dirs.iter().map(|dir| root.join(dir)).collect();
            find_vulkan_icd(&dirs, vendor, arch)
        };
        let manifest = |dir: &str, name: &str| {
            let path = root.join(dir).join("vulkan/icd.d").join(name);
            Some(path.to_string_lossy().into_owned())
        };

        let fedora_64 = manifest("fedora", "intel_icd.x86_64.json");
        assert_eq!(find(&["fedora"], VENDOR_INTEL, "x86_64"), fedora_64);
        let fedora_32 = manifest("fedora", "intel_icd.i686.json");
        assert_eq!(find(&["fedora"], VENDOR_INTEL, "x86"), fedora_32);
        assert_eq!(find(&["fedora"], VENDOR_INTEL, "aarch64"), None);
        let radeon_64 = manifest("fedora", "radeon_icd.x86_64.json");
        assert_eq!(find(&["fedora"], VENDOR_AMD, "x86_64"), radeon_64);
        let radeon_32 = manifest("fedora", "radeon_icd.i686.json");
        assert_eq!(find(&["fedora"], VENDOR_AMD, "x86"), radeon_32);

        for arch in ["x86_64", "x86", "aarch64"] {
            let debian = manifest("debian", "intel_icd.json");
            assert_eq!(find(&["debian"], VENDOR_INTEL, arch), debian, "{arch}");
        }

        // NixOS, with /run/opengl-driver-32/share listed first.
        let nix = ["nix32", "nix64"];
        let nix_64 = manifest("nix64", "intel_icd.x86_64.json");
        assert_eq!(find(&nix, VENDOR_INTEL, "x86_64"), nix_64);
        let nix_32 = manifest("nix32", "intel_icd.i686.json");
        assert_eq!(find(&nix, VENDOR_INTEL, "x86"), nix_32);

        let by_bits = ["arch32", "arch64"];
        let bits_64 = manifest("arch64", "intel_icd.json");
        assert_eq!(find(&by_bits, VENDOR_INTEL, "x86_64"), bits_64);
        let bits_32 = manifest("arch32", "intel_icd.json");
        assert_eq!(find(&by_bits, VENDOR_INTEL, "x86"), bits_32);

        let by_header = ["paths32", "paths64"];
        let header_64 = manifest("paths64", "intel_icd.json");
        assert_eq!(find(&by_header, VENDOR_INTEL, "x86_64"), header_64);
        let header_32 = manifest("paths32", "intel_icd.json");
        assert_eq!(find(&by_header, VENDOR_INTEL, "x86"), header_32);

        // `intel_icd` in any dir before `intel_hasvk_icd`, which still
        // counts when it is all there is.
        let hasvk_first = ["hasvk_only", "fedora"];
        assert_eq!(find(&hasvk_first, VENDOR_INTEL, "x86_64"), fedora_64);
        let hasvk_only = manifest("hasvk_only", "intel_hasvk_icd.x86_64.json");
        assert_eq!(find(&["hasvk_only"], VENDOR_INTEL, "x86_64"), hasvk_only);
    }

    /// What can't be read or told apart still fits, as every manifest did
    /// before: one that isn't JSON or has no `ICD`, or names a library
    /// that is missing, isn't ELF or is for a machine `elf_arch` doesn't
    /// know. A `library_arch` that is neither "32" nor "64" leaves it to
    /// `library_path`, as in the loader. A name that is neither
    /// `<prefix>.json` nor `<prefix>.<cpu>.json` never fits.
    #[test]
    fn a_manifest_it_cant_tell_apart_still_fits() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let not_elf = root.join("not-elf/libvulkan_intel.so");
        fs::create_dir_all(not_elf.parent().unwrap()).unwrap();
        fs::write(&not_elf, "INPUT(libvulkan_intel.so.1)\n").unwrap();
        let riscv32 = root.join("riscv32/libvulkan_intel.so");
        fs::create_dir_all(riscv32.parent().unwrap()).unwrap();
        fs::write(&riscv32, elf_head(1, 1, 243)).unwrap();
        for (dir, text) in [
            ("not-json", "not json".to_owned()),
            ("no-icd", "{}".to_owned()),
            ("odd-arch", icd_json("libvulkan_intel.so", Some("x86_64"))),
            ("missing", icd_json("/nonexistent/libvulkan_intel.so", None)),
            ("not-elf", icd_json(&not_elf.to_string_lossy(), None)),
            ("riscv32", icd_json(&riscv32.to_string_lossy(), None)),
        ] {
            write_manifest(root, dir, "intel_icd.json", &text);
            let found = find_vulkan_icd(&[root.join(dir)], VENDOR_INTEL, "x86_64");
            let manifest = root.join(dir).join("vulkan/icd.d/intel_icd.json");
            assert_eq!(found.as_deref(), manifest.to_str(), "{dir}");
        }
        write_manifest(root, "debug", "intel_icd_debug.json", "{}");
        write_manifest(root, "debug", "intel_icd.x86_64.debug.json", "{}");
        let found = find_vulkan_icd(&[root.join("debug")], VENDOR_INTEL, "x86_64");
        assert_eq!(found, None);
    }

    /// A library that isn't a regular file (a FIFO here, a device alike)
    /// is never opened: `main()` neither waits for a writer nor opens a
    /// GPU, and the manifest fits as one it can't tell apart.
    #[test]
    fn never_opens_a_library_that_isnt_a_regular_file() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fifo = tmp.path().join("libvulkan_intel.so");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: a valid NUL-terminated path; mkfifo only creates the node.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let text = icd_json(&fifo.to_string_lossy(), None);
        write_manifest(tmp.path(), "share", "intel_icd.json", &text);
        let dirs = vec![tmp.path().join("share")];
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(find_vulkan_icd(&dirs, VENDOR_INTEL, "x86_64"));
        });
        let found = receiver
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| {
                // Let the stuck lookup go (a reader waits) before failing.
                let _ = fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&fifo);
                panic!("the manifest lookup waited on a FIFO");
            });
        let manifest = tmp.path().join("share/vulkan/icd.d/intel_icd.json");
        assert_eq!(found.as_deref(), manifest.to_str());
    }

    #[test]
    fn tells_the_architecture_from_a_manifests_name() {
        assert_eq!(manifest_cpu("intel_icd.json", "intel_icd"), Some(None));
        assert_eq!(
            manifest_cpu("intel_icd.x86_64.json", "intel_icd"),
            Some(Some("x86_64"))
        );
        assert_eq!(manifest_cpu("intel_icd_debug.json", "intel_icd"), None);
        assert_eq!(
            manifest_cpu("intel_hasvk_icd.x86_64.json", "intel_icd"),
            None
        );
        assert_eq!(manifest_cpu("intel_icd..json", "intel_icd"), None);
        assert_eq!(manifest_cpu("intel_icd.x86_64.old.json", "intel_icd"), None);
        for (cpu, arch) in [
            ("x86_64", Some("x86_64")),
            ("i686", Some("x86")),
            ("i386", Some("x86")),
            ("aarch64", Some("aarch64")),
            ("arm64", Some("aarch64")),
            ("armv7l", Some("arm")),
            ("ppc64le", Some("powerpc64")),
            ("mips64", None),
        ] {
            assert_eq!(mesa_cpu_arch(cpu), arch, "{cpu}");
        }
    }

    #[test]
    fn reads_the_architecture_from_an_elf_header() {
        assert_eq!(elf_arch(&elf_head(2, 1, 62)), Some("x86_64"));
        assert_eq!(elf_arch(&elf_head(1, 1, 3)), Some("x86"));
        assert_eq!(elf_arch(&elf_head(2, 1, 183)), Some("aarch64"));
        // Big-endian: e_machine reads in the file's byte order.
        assert_eq!(elf_arch(&elf_head(2, 2, 22)), Some("s390x"));
        // x32 (a 32-bit x86-64 ABI) and an unknown byte order: not told.
        assert_eq!(elf_arch(&elf_head(1, 1, 62)), None);
        assert_eq!(elf_arch(&elf_head(2, 3, 62)), None);
        let mut script = [b' '; 20];
        script[..9].copy_from_slice(b"#!/bin/sh");
        assert_eq!(elf_arch(&script), None);
    }

    /// Qrec runs from an AppImage when `$APPDIR` holds its executable, as
    /// given or with symlinks resolved; an `APPDIR` leaked into a qrec
    /// installed elsewhere, or a relative one, doesn't count.
    #[test]
    fn the_appimage_is_the_folder_that_holds_this_executable() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let appdir = root.join(".mount_Qrec1a2b3c");
        let exe = appdir.join("bin/qrec");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "").unwrap();
        let dir = appdir.as_os_str();
        assert_eq!(
            appimage_dir(Some(dir), Some(&exe)).as_deref(),
            Some(appdir.to_str().unwrap())
        );
        // Through a symlink to the mount.
        let link = root.join("link");
        std::os::unix::fs::symlink(&appdir, &link).unwrap();
        assert!(appimage_dir(Some(link.as_os_str()), Some(&exe)).is_some());
        // A host qrec started from another AppImage's terminal.
        let host = root.join("usr/bin/qrec");
        fs::create_dir_all(host.parent().unwrap()).unwrap();
        fs::write(&host, "").unwrap();
        assert_eq!(appimage_dir(Some(dir), Some(&host)), None);
        for odd in ["", "relative", "."] {
            assert_eq!(
                appimage_dir(Some(OsStr::new(odd)), Some(&exe)),
                None,
                "{odd:?}"
            );
        }
        assert_eq!(appimage_dir(None, Some(&exe)), None);
        assert_eq!(appimage_dir(Some(dir), None), None);
    }

    /// access(2) says whether a node's device file may be opened, without
    /// opening it: a container that didn't get the device has none.
    #[test]
    fn node_access_checks_without_opening() {
        let tmp = tempfile::tempdir().unwrap();
        let there = tmp.path().join("renderD128");
        fs::write(&there, "").unwrap();
        let at = |path: &Path| RenderNode {
            path: path.to_string_lossy().into_owned(),
            ..node(128, Some(VENDOR_INTEL))
        };
        let access = node_access(&[at(&there), at(&tmp.path().join("renderD129"))]);
        assert_eq!(access[0].error, None);
        assert_eq!(
            access[1].error.as_deref(),
            Some("No such file or directory (os error 2)")
        );
        // Read-only: not enough to draw with (root may open anything).
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&there, fs::Permissions::from_mode(0o444)).unwrap();
        // SAFETY: geteuid(2) has no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(
                node_access(&[at(&there)])[0].error.as_deref(),
                Some("Permission denied (os error 13)")
            );
        }
    }

    /// The window's (`for_gui`) or the CLI's plan from an AppImage
    /// (`appdir`) whose start (sharun) set `env`, with the bundle's
    /// manifests and `access` to the nodes.
    fn appimage_plan(
        nodes: &[RenderNode],
        access: &[NodeAccess],
        for_gui: bool,
        vars: &[(&str, &str)],
    ) -> GpuEnvPlan {
        appimage_plan_on(nodes, &[], access, for_gui, vars)
    }

    /// [`appimage_plan`] on a machine whose DRM cards are `cards`.
    fn appimage_plan_on(
        nodes: &[RenderNode],
        cards: &[DrmCard],
        access: &[NodeAccess],
        for_gui: bool,
        vars: &[(&str, &str)],
    ) -> GpuEnvPlan {
        let env = |key: &str| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_owned())
        };
        let choice = effective_va_device(None, None, nodes);
        let driver = choice
            .as_ref()
            .and_then(|c| node_for(&c.device, nodes))
            .and_then(|n| libva_driver_for(n.vendor?, n.device_id, &VaDrivers::default()));
        plan_gpu_env(&GpuEnvInputs {
            choice: choice.as_ref(),
            nodes,
            for_gui,
            env: &env,
            mesa_egl_vendor: Some(format!("{APPDIR}/share/glvnd/egl_vendor.d/50_mesa.json")),
            vulkan_icd: Some(format!("{APPDIR}/share/vulkan/icd.d/intel_icd.json")),
            va_driver: driver,
            appdir: Some(APPDIR),
            access,
            cards,
        })
    }

    const APPDIR: &str = "/tmp/.mount_Qrec1a2b3c";

    /// Every node there, as access(2) found it: `None` opens.
    fn opens(nodes: &[RenderNode], error: Option<&str>) -> Vec<NodeAccess> {
        nodes
            .iter()
            .map(|n| NodeAccess {
                path: n.path.clone(),
                error: error.map(str::to_owned),
            })
            .collect()
    }

    /// Inside an AppImage the values pointing into it are the bundle's:
    /// sharun's `VK_DRIVER_FILES` (the bundled drivers, NVIDIA's host one
    /// added) and, with NVIDIA's module loaded, its
    /// `__EGL_VENDOR_LIBRARY_FILENAMES` (NVIDIA's vendor first). Qrec's
    /// rule replaces them: the window's EGL on the bundled Mesa whenever
    /// the chosen node is Intel's or AMD's (NVIDIA there or not), and every
    /// process's Vulkan on the chosen vendor's bundled driver when NVIDIA
    /// is there; while NVIDIA drives a screen, neither, and sharun's stay.
    /// A user's own values, which point elsewhere, stay; a user's
    /// `VK_ICD_FILENAMES` goes into sharun's `VK_DRIVER_FILES`, which the
    /// Vulkan loader reads instead of it.
    #[test]
    fn an_appimage_replaces_its_own_gpu_values_and_keeps_the_users() {
        let keys = |plan: &GpuEnvPlan| -> Vec<(String, String, Option<String>)> {
            plan.changes
                .iter()
                .map(|c| (c.key.clone(), c.value.clone(), c.previous.clone()))
                .collect()
        };
        let set = |key: &str, value: String, previous: Option<&str>| {
            (key.to_owned(), value, previous.map(str::to_owned))
        };
        let mesa = format!("{APPDIR}/share/glvnd/egl_vendor.d/50_mesa.json");
        let anv = format!("{APPDIR}/share/vulkan/icd.d/intel_icd.json");
        let sharun_egl = format!("/usr/share/glvnd/egl_vendor.d/10_nvidia.json:{mesa}");
        let sharun_vk =
            format!("{APPDIR}/share/vulkan/icd.d:/usr/share/vulkan/icd.d/nvidia_icd.json");

        // The dev box (Intel and NVIDIA, NVIDIA's module loaded).
        let dev_box = [
            node(128, Some(VENDOR_INTEL)),
            node(129, Some(VENDOR_NVIDIA)),
        ];
        let sharun = [
            (EGL_VENDOR_FILES, sharun_egl.as_str()),
            (VK_DRIVER_FILES, sharun_vk.as_str()),
        ];
        let plan = appimage_plan(&dev_box, &opens(&dev_box, None), true, &sharun);
        assert_eq!(
            keys(&plan),
            [
                set(LIBVA_DRIVER_NAME, "iHD".into(), None),
                set(EGL_VENDOR_FILES, mesa.clone(), Some(&sharun_egl)),
                set(VK_DRIVER_FILES, anv.clone(), Some(&sharun_vk)),
                set(VK_ICD_FILENAMES, anv.clone(), None),
                set(GDK_DISABLE, "vulkan".into(), None),
            ]
        );
        assert_eq!(
            plan.notes,
            [
                "__EGL_VENDOR_LIBRARY_FILENAMES came with the AppImage, not from the user: Qrec \
              pins the bundled Mesa"
            ]
        );
        // The CLI (`qrec doctor`, or one that starts the headless host)
        // replaces sharun's Vulkan list too; EGL and GTK's renderer are the
        // window's.
        let plan = appimage_plan(&dev_box, &opens(&dev_box, None), false, &sharun);
        assert_eq!(
            keys(&plan),
            [
                set(LIBVA_DRIVER_NAME, "iHD".into(), None),
                set(VK_DRIVER_FILES, anv.clone(), Some(&sharun_vk)),
                set(VK_ICD_FILENAMES, anv.clone(), None),
            ]
        );
        assert!(plan.notes.is_empty(), "{plan:?}");

        // Intel alone: sharun set Vulkan only; EGL still goes to the bundled
        // Mesa, never the host's, and Vulkan stays the bundle's.
        let intel = [node(128, Some(VENDOR_INTEL))];
        let bundled_vk = format!("{APPDIR}/share/vulkan/icd.d");
        let plan = appimage_plan(
            &intel,
            &opens(&intel, None),
            true,
            &[(VK_DRIVER_FILES, &bundled_vk)],
        );
        assert_eq!(
            keys(&plan),
            [
                set(LIBVA_DRIVER_NAME, "iHD".into(), None),
                set(EGL_VENDOR_FILES, mesa.clone(), None),
                set(GDK_DISABLE, "vulkan".into(), None),
            ]
        );
        assert!(plan.notes.is_empty(), "{plan:?}");

        // The user's own values, outside the AppImage, stay, and count: the
        // Vulkan loader reads VK_DRIVER_FILES instead of VK_ICD_FILENAMES
        // when both are set, so sharun's list gives way to the user's.
        let users_vk = "/usr/share/vulkan/icd.d/nvidia_icd.json";
        let plan = appimage_plan(
            &dev_box,
            &opens(&dev_box, None),
            true,
            &[
                (
                    EGL_VENDOR_FILES,
                    "/usr/share/glvnd/egl_vendor.d/10_nvidia.json",
                ),
                (VK_ICD_FILENAMES, users_vk),
                (VK_DRIVER_FILES, &sharun_vk),
            ],
        );
        assert_eq!(
            keys(&plan),
            [
                set(LIBVA_DRIVER_NAME, "iHD".into(), None),
                set(VK_DRIVER_FILES, users_vk.into(), Some(&sharun_vk)),
                set(GDK_DISABLE, "vulkan".into(), None),
            ]
        );
        let given = "VK_ICD_FILENAMES is set by the user, and VK_DRIVER_FILES, which the Vulkan \
                     loader reads instead of it, came with the AppImage: Qrec gives \
                     VK_DRIVER_FILES the user's value";
        assert_eq!(
            plan.notes,
            [
                "__EGL_VENDOR_LIBRARY_FILENAMES is set by the user; left alone",
                given,
            ]
        );
        // The same in the CLI, with the user keeping Vulkan on Intel.
        let users_intel = "/usr/share/vulkan/icd.d/intel_icd.x86_64.json";
        let plan = appimage_plan(
            &dev_box,
            &opens(&dev_box, None),
            false,
            &[
                (VK_ICD_FILENAMES, users_intel),
                (VK_DRIVER_FILES, &sharun_vk),
            ],
        );
        assert_eq!(
            keys(&plan),
            [
                set(LIBVA_DRIVER_NAME, "iHD".into(), None),
                set(VK_DRIVER_FILES, users_intel.into(), Some(&sharun_vk)),
            ]
        );
        assert_eq!(plan.notes, [given]);

        // While NVIDIA drives a screen Qrec pins neither, and sharun's lists
        // stay: the host's NVIDIA EGL first, then the bundled Mesa; the
        // bundled Vulkan drivers and the host's NVIDIA one. libva's driver
        // and GTK's renderer are still Qrec's.
        let screens = [
            drm_card("card0", Some(VENDOR_INTEL), Some(false), &[]),
            drm_card("card1", Some(VENDOR_NVIDIA), Some(true), &["DP-1"]),
        ];
        let plan = appimage_plan_on(&dev_box, &screens, &opens(&dev_box, None), true, &sharun);
        assert_eq!(
            keys(&plan),
            [
                set(LIBVA_DRIVER_NAME, "iHD".into(), None),
                set(GDK_DISABLE, "vulkan".into(), None),
            ]
        );
        assert_eq!(
            plan.notes,
            [
                "NVIDIA drives a screen (card1: DP-1 connected): EGL and Vulkan aren't pinned \
                 away from it"
            ]
        );
        let plan = appimage_plan_on(&dev_box, &screens, &opens(&dev_box, None), false, &sharun);
        assert_eq!(keys(&plan), [set(LIBVA_DRIVER_NAME, "iHD".into(), None)]);
        assert_eq!(
            plan.notes,
            ["NVIDIA drives a screen (card1: DP-1 connected): Vulkan isn't pinned away from it"]
        );

        // NVIDIA alone: no Intel or AMD node to pin to; sharun's NVIDIA-first
        // EGL stays, so NVIDIA's driver draws.
        let nvidia = [node(128, Some(VENDOR_NVIDIA))];
        let plan = appimage_plan(
            &nvidia,
            &opens(&nvidia, None),
            true,
            &[(EGL_VENDOR_FILES, &sharun_egl)],
        );
        assert_eq!(keys(&plan), [set(GDK_DISABLE, "vulkan".into(), None)]);

        // A host qrec (no AppImage) takes the same values for the user's.
        let choice = effective_va_device(None, None, &dev_box).unwrap();
        let plan = plan_with(Some(&choice), &dev_box, true, &sharun);
        assert_eq!(plan.notes.len(), 2, "{plan:?}");
        assert!(plan.changes.iter().all(|c| c.key != EGL_VENDOR_FILES));
    }

    /// Inside an AppImage with no render node it may open (a container
    /// without `/dev/dri`, a VM without 3D, a user the node's group leaves
    /// out), the window draws with Cairo: `GDK_DISABLE=gl,vulkan`, noted
    /// with why. Not when one node opens, not outside an AppImage (a
    /// distribution's Mesa has llvmpipe), never over the user's renderer.
    #[test]
    fn an_appimage_without_a_render_node_draws_with_cairo() {
        let gdk = |plan: &GpuEnvPlan| -> Vec<String> {
            plan.changes
                .iter()
                .filter(|c| c.key == GDK_DISABLE || c.key == GSK_RENDERER)
                .map(|c| format!("{}={}", c.key, c.value))
                .collect()
        };
        let container = [
            node(128, Some(VENDOR_INTEL)),
            node(129, Some(VENDOR_NVIDIA)),
        ];
        let missing = opens(&container, Some("No such file or directory (os error 2)"));
        let plan = appimage_plan(&container, &missing, true, &[]);
        assert_eq!(gdk(&plan), ["GDK_DISABLE=gl,vulkan"]);
        assert_eq!(
            plan.notes.last().unwrap(),
            "no render node can be opened (/dev/dri/renderD128: No such file or directory \
             (os error 2); /dev/dri/renderD129: No such file or directory (os error 2)): the \
             window draws with Cairo (GDK_DISABLE=gl,vulkan), since the AppImage's Mesa has no \
             llvmpipe and its softpipe is slow"
        );
        // No node in sysfs at all.
        let plan = appimage_plan(&[], &[], true, &[]);
        assert_eq!(gdk(&plan), ["GDK_DISABLE=gl,vulkan"]);
        assert!(
            plan.notes
                .last()
                .unwrap()
                .starts_with("no GPU render node: ")
        );
        // One node opens (the container got the Intel one): GSK GL.
        let mut one = missing.clone();
        one[0].error = None;
        assert_eq!(
            gdk(&appimage_plan(&container, &one, true, &[])),
            ["GDK_DISABLE=vulkan"]
        );
        // The user's renderer stays, and the note says what Qrec would set.
        let plan = appimage_plan(&container, &missing, true, &[(GSK_RENDERER, "ngl")]);
        assert!(gdk(&plan).is_empty(), "{plan:?}");
        assert_eq!(
            plan.notes.last().unwrap(),
            "GSK_RENDERER=ngl set by the user: the Qrec window renders as it says (Qrec would \
             set GDK_DISABLE=gl,vulkan)"
        );
        // A host qrec without a node keeps GL: llvmpipe draws it. The CLI
        // and hosts draw nothing.
        let choice = effective_va_device(None, None, &container);
        let env = |_: &str| -> Option<String> { None };
        let plan = |for_gui: bool, appdir: Option<&str>| {
            plan_gpu_env(&GpuEnvInputs {
                choice: choice.as_ref(),
                nodes: &container,
                for_gui,
                env: &env,
                mesa_egl_vendor: None,
                vulkan_icd: None,
                va_driver: Some(DRIVER_IHD),
                appdir,
                access: &missing,
                cards: &[],
            })
        };
        assert_eq!(gdk(&plan(true, None)), ["GDK_DISABLE=vulkan"]);
        assert!(gdk(&plan(false, Some(APPDIR))).is_empty());
    }

    /// The startup report as the doctor and the logs print it.
    #[test]
    fn the_startup_report_reads_a_line_each() {
        let report = GpuReport {
            nodes: Vec::new(),
            choice: None,
            changes: vec![
                EnvChange {
                    key: LIBVA_DRIVER_NAME.into(),
                    value: "iHD".into(),
                    previous: Some("nvidia".into()),
                },
                EnvChange {
                    key: GDK_DISABLE.into(),
                    value: "gl,vulkan".into(),
                    previous: None,
                },
            ],
            notes: vec!["no GPU render node: …".into()],
            applied: true,
        };
        assert_eq!(
            report.lines(),
            [
                "set LIBVA_DRIVER_NAME=iHD (was nvidia)",
                "set GDK_DISABLE=gl,vulkan",
                "no GPU render node: …",
            ]
        );
        let unapplied = GpuReport {
            applied: false,
            ..report
        };
        assert_eq!(
            unapplied.lines()[2],
            "those changes were not applied (more than one thread)"
        );
    }

    /// The EGL pin is the vendor file Qrec set: none when it set none (the
    /// user's value, no NVIDIA) or set nothing (another thread ran).
    #[test]
    fn the_startup_report_names_the_egl_pin() {
        const MESA: &str = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";
        let change = |key: &str, value: &str| EnvChange {
            key: key.into(),
            value: value.into(),
            previous: None,
        };
        let report = GpuReport {
            nodes: Vec::new(),
            choice: None,
            changes: vec![
                change(LIBVA_DRIVER_NAME, "iHD"),
                change(EGL_VENDOR_FILES, MESA),
                change(GDK_DISABLE, "vulkan"),
            ],
            notes: Vec::new(),
            applied: true,
        };
        assert_eq!(report.egl_pin(), Some(MESA));
        let unapplied = GpuReport {
            applied: false,
            ..report.clone()
        };
        assert_eq!(unapplied.egl_pin(), None);
        let users = GpuReport {
            changes: vec![change(LIBVA_DRIVER_NAME, "iHD")],
            notes: vec![format!("{EGL_VENDOR_FILES} is set by the user; left alone")],
            ..report
        };
        assert_eq!(users.egl_pin(), None);
    }

    #[test]
    fn project_dir_comes_from_args_or_cwd() {
        let tmp = tempfile::tempdir().unwrap();
        let args = |list: &[&str]| -> Vec<OsString> { list.iter().map(OsString::from).collect() };
        let cwd = tmp.path();
        assert_eq!(
            project_dir_from_args(&args(&["qrec", "--project", "/p", "status"]), Some(cwd)),
            Some(PathBuf::from("/p"))
        );
        assert_eq!(
            project_dir_from_args(&args(&["qrec", "--project=rel", "status"]), Some(cwd)),
            Some(cwd.join("rel"))
        );
        // After `--` it's an argument, not a flag.
        assert_eq!(
            project_dir_from_args(&args(&["qrec", "--", "--project", "/p"]), Some(cwd)),
            None
        );
        // The cwd counts only when it holds qrec.json.
        assert_eq!(project_dir_from_args(&args(&["qrec"]), Some(cwd)), None);
        fs::write(
            cwd.join("qrec.json"),
            r#"{"recording":{"vaapiDevice":"/dev/dri/renderD129"}}"#,
        )
        .unwrap();
        assert_eq!(
            project_dir_from_args(&args(&["qrec"]), Some(cwd)),
            Some(cwd.to_path_buf())
        );
        assert_eq!(
            project_va_device(cwd).as_deref(),
            Some("/dev/dri/renderD129")
        );
        fs::write(
            cwd.join("qrec.json"),
            r#"{"recording":{"vaapiDevice":null}}"#,
        )
        .unwrap();
        assert_eq!(project_va_device(cwd), None);
        fs::write(cwd.join("qrec.json"), "not json").unwrap();
        assert_eq!(project_va_device(cwd), None);
    }

    #[test]
    fn reads_the_configured_vaapi_device() {
        let cases = [
            (
                "[encoder]\nvaapi_device = \"/dev/dri/renderD129\"\n",
                Some("/dev/dri/renderD129"),
            ),
            (
                "theme = \"swamp-night\"\n[encoder] # GPU\npreference = \"vaapi\"\nvaapi_device = '/dev/dri/renderD130' # intel\n",
                Some("/dev/dri/renderD130"),
            ),
            ("encoder.vaapi_device = \"/dev/x\"\n", Some("/dev/x")),
            ("[ui]\nvaapi_device = \"/dev/x\"\n", None),
            ("[encoder]\n# vaapi_device = \"/dev/x\"\n", None),
            (
                "[encoder]\nvaapi_device = \"a\\\"b\\u0041\"\n",
                Some("a\"bA"),
            ),
            ("[encoder]\nvaapi_device = \"unterminated\n", None),
            ("", None),
        ];
        let tmp = tempfile::tempdir().unwrap();
        for (text, expected) in cases {
            let file = tmp.path().join("config.toml");
            fs::write(&file, text).unwrap();
            assert_eq!(config_va_device(&file).as_deref(), expected, "{text:?}");
        }
        assert_eq!(config_va_device(&tmp.path().join("missing.toml")), None);
    }

    #[test]
    fn never_mutates_a_threaded_process() {
        let change = EnvChange {
            key: "QREC_GPU_TEST_NEVER_SET".into(),
            value: "1".into(),
            previous: None,
        };
        let err = apply_changes(std::slice::from_ref(&change), Some(3)).unwrap_err();
        assert!(err.contains("already runs 3 threads"), "{err}");
        let err = apply_changes(std::slice::from_ref(&change), None).unwrap_err();
        assert!(err.contains("unknown number"), "{err}");
        assert_eq!(apply_changes(&[], Some(3)), Ok(Vec::new()));
        assert!(std::env::var_os("QREC_GPU_TEST_NEVER_SET").is_none());
        // Test binaries run several threads.
        assert!(thread_count().unwrap() > 1);

        // A device that isn't a render node: nothing to set, nothing applied.
        let report = prepare_gpu_env(&GpuInputs {
            project_device: None,
            config_device: Some("/dev/null".into()),
            for_gui: false,
            appdir: None,
        });
        assert_eq!(report.choice.as_ref().unwrap().origin, DeviceOrigin::Config);
        // No GPU variable; the GStreamer ones (step 5) aren't applied here,
        // and no copy of a plugin folder is built (gst_plugins).
        let gstreamer = [
            GST_REGISTRY,
            gst_plugins::PLUGIN_PATH,
            gst_plugins::PLUGIN_SYSTEM_PATH,
        ];
        assert!(
            report
                .changes
                .iter()
                .all(|c| gstreamer.contains(&c.key.as_str())
                    || EFFECT_PLUGIN_PATHS.contains(&c.key.as_str())),
            "{report:?}"
        );
        assert_eq!(report.applied, report.changes.is_empty(), "{report:?}");
        assert!(startup_report().is_some());
        // Nothing was set, so nothing is given back to what the process
        // starts.
        assert!(startup_restores().is_empty());
    }

    /// Bytes as `std::env::var_os` gives them, UTF-8 or not.
    fn raw(bytes: &[u8]) -> OsString {
        std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec())
    }

    fn set(key: &str, value: &str) -> EnvChange {
        EnvChange {
            key: key.into(),
            value: value.into(),
            previous: None,
        }
    }

    /// Each key once, where the changes first name it, with its value from
    /// before them: an empty value and an unset one stay apart, and bytes
    /// that aren't UTF-8 come back as they were.
    #[test]
    fn env_restores_keep_each_keys_first_value() {
        let before: BTreeMap<&str, OsString> = [
            ("A", OsString::from("user")),
            ("EMPTY", OsString::new()),
            ("RAW", raw(b"/home/me/\xffladspa")),
        ]
        .into();
        let read = |key: &str| before.get(key).cloned();
        let changes = [
            set("A", "1"),
            set("B", "2"),
            set("EMPTY", "x"),
            set("A", "3"),
            set("RAW", ""),
            set("B", ""),
        ];
        let restores = env_restores(&changes, &read);
        let got: Vec<(&str, Option<&OsStr>)> = restores
            .iter()
            .map(|r| (r.key.as_str(), r.original.as_deref()))
            .collect();
        let bytes = raw(b"/home/me/\xffladspa");
        assert_eq!(
            got,
            [
                ("A", Some(OsStr::new("user"))),
                ("B", None),
                ("EMPTY", Some(OsStr::new(""))),
                ("RAW", Some(bytes.as_os_str())),
            ]
        );
        assert!(env_restores(&[], &read).is_empty());
    }

    /// The startup's own plans, set over an environment and then undone by
    /// their restores, give it back byte for byte (A§8.10): the window's
    /// pins next to an NVIDIA GPU, the Vulkan ones included, GStreamer's
    /// registry and effect paths, and the plugin path variables that put a
    /// copy without the GPU probers in place of a folder. Each comes back
    /// as it was: unset (`GST_PLUGIN_SYSTEM_PATH_1_0`, whose list came from
    /// the unsuffixed variable, which no change touches), empty
    /// (`VK_ICD_FILENAMES`, which the plan reads as unset) or not UTF-8
    /// (`LADSPA_PATH`, which the plan can't read), where
    /// `EnvChange::previous` says `None` for the last two.
    #[test]
    fn the_startup_restores_give_back_every_variable_it_set() {
        let before: BTreeMap<String, OsString> = [
            ("XDG_CACHE_HOME", OsString::from("/home/me/.cache")),
            ("XDG_RUNTIME_DIR", "/run/user/1000".into()),
            (LIBVA_DRIVER_NAME, "radeonsi".into()),
            (VK_ICD_FILENAMES, OsString::new()),
            ("LADSPA_PATH", raw(b"/home/me/\xffladspa")),
            (gst_plugins::PLUGIN_PATH, "/opt/gst".into()),
            ("GST_PLUGIN_SYSTEM_PATH", "/usr/lib/gstreamer-1.0".into()),
        ]
        .map(|(key, value)| (key.to_owned(), value))
        .into();
        // What the plans read (`std::env::var`): bytes that aren't UTF-8
        // read as unset.
        let env = |key: &str| {
            before
                .get(key)
                .and_then(|value| value.to_str())
                .map(str::to_owned)
        };
        let nodes = [
            node(128, Some(VENDOR_NVIDIA)),
            node(129, Some(VENDOR_INTEL)),
        ];
        let intel = effective_va_device(None, None, &nodes).unwrap();
        let gpu = plan_gpu_env(&GpuEnvInputs {
            choice: Some(&intel),
            nodes: &nodes,
            for_gui: true,
            env: &env,
            mesa_egl_vendor: Some(
                "/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json".into(),
            ),
            vulkan_icd: Some("/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json".into()),
            va_driver: Some(DRIVER_IHD),
            appdir: None,
            access: &[],
            cards: &[],
        });
        let gst = plan_gst_env(&env);
        let folder = |names: &[&str]| gst_plugins::Folder {
            ino: 7,
            names: names.iter().map(OsString::from).collect(),
        };
        let list = |path: &Path| match path.to_str()? {
            "/opt/gst" => Some(folder(&["libgstmine.so", "libgstvulkan.so"])),
            "/usr/lib/gstreamer-1.0" => {
                Some(folder(&["libgstcoreelements.so", "libgstnvcodec.so"]))
            }
            _ => None,
        };
        let plugins = gst_plugins::prepare_with(
            &gst_plugins::FilterInputs {
                env: &env,
                libgstreamer_dir: None,
                list: &list,
            },
            false,
        );
        // Merged as `prepare_gpu_env` merges them.
        let changes: Vec<EnvChange> = gpu
            .changes
            .into_iter()
            .chain(gst.changes)
            .chain(plugins.changes)
            .collect();
        let keys: Vec<&str> = changes.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                LIBVA_DRIVER_NAME,
                EGL_VENDOR_FILES,
                VK_DRIVER_FILES,
                VK_ICD_FILENAMES,
                GDK_DISABLE,
                GST_REGISTRY,
                "LV2_PATH",
                "LADSPA_PATH",
                "FREI0R_PATH",
                gst_plugins::PLUGIN_PATH,
                gst_plugins::PLUGIN_SYSTEM_PATH,
            ]
        );
        let previous = |key: &str| {
            changes
                .iter()
                .find(|c| c.key == key)
                .and_then(|c| c.previous.clone())
        };
        assert_eq!(
            (previous(VK_ICD_FILENAMES), previous("LADSPA_PATH")),
            (None, None)
        );

        let restores = env_restores(&changes, &|key| before.get(key).cloned());
        let restored: Vec<&str> = restores.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(restored, keys);
        let original = |key: &str| {
            restores
                .iter()
                .find(|r| r.key == key)
                .map(|r| r.original.clone())
        };
        assert_eq!(original(gst_plugins::PLUGIN_SYSTEM_PATH), Some(None));
        assert_eq!(
            original(gst_plugins::PLUGIN_PATH),
            Some(Some("/opt/gst".into()))
        );
        assert_eq!(original(VK_DRIVER_FILES), Some(None));
        assert_eq!(original(VK_ICD_FILENAMES), Some(Some(OsString::new())));
        assert_eq!(
            original("LADSPA_PATH"),
            Some(Some(raw(b"/home/me/\xffladspa")))
        );
        assert_eq!(original(LIBVA_DRIVER_NAME), Some(Some("radeonsi".into())));
        assert_eq!(original("GST_PLUGIN_SYSTEM_PATH"), None);

        let mut after = before.clone();
        for change in &changes {
            after.insert(change.key.clone(), OsString::from(&change.value));
        }
        assert_ne!(after, before);
        for restore in &restores {
            match &restore.original {
                Some(value) => after.insert(restore.key.clone(), value.clone()),
                None => after.remove(&restore.key),
            };
        }
        assert_eq!(after, before);
    }

    /// A process Qrec starts as Qrec (the picker's `exec` of a project)
    /// gets the originals back: each set as it was, raw and empty values
    /// too, or removed where there was none.
    #[test]
    fn restore_startup_env_sets_and_removes() {
        let mut command = std::process::Command::new("true");
        restore_startup_env(
            &mut command,
            &[
                EnvRestore {
                    key: "QREC_A".into(),
                    original: Some("1".into()),
                },
                EnvRestore {
                    key: "QREC_B".into(),
                    original: None,
                },
                EnvRestore {
                    key: "QREC_C".into(),
                    original: Some(raw(b"\xff")),
                },
                EnvRestore {
                    key: "QREC_D".into(),
                    original: Some(OsString::new()),
                },
            ],
        );
        let byte = raw(b"\xff");
        let envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        assert_eq!(
            envs,
            [
                (OsStr::new("QREC_A"), Some(OsStr::new("1"))),
                (OsStr::new("QREC_B"), None),
                (OsStr::new("QREC_C"), Some(byte.as_os_str())),
                (OsStr::new("QREC_D"), Some(OsStr::new(""))),
            ]
        );
    }

    mod restores {
        use std::collections::{BTreeMap, BTreeSet};
        use std::ffi::OsString;

        use proptest::prelude::*;

        use super::super::{EnvChange, env_restores};

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(256))]

            /// Whatever the environment held, empty values included, and
            /// whatever the changes set, in any order and as many times:
            /// setting them, then their restores, gives it back, and each
            /// key they set is restored once.
            #[test]
            fn restores_give_back_the_starting_environment(
                before in proptest::collection::btree_map(
                    "[A-D]", proptest::option::of("[a-z:/]{0,6}"), 0..4),
                changes in proptest::collection::vec(("[A-D]", "[a-z:/]{0,6}"), 0..8),
            ) {
                let start: BTreeMap<String, OsString> = before
                    .into_iter()
                    .filter_map(|(key, value)| Some((key, OsString::from(value?))))
                    .collect();
                let changes: Vec<EnvChange> = changes
                    .into_iter()
                    .map(|(key, value)| EnvChange { key, value, previous: None })
                    .collect();
                let restores = env_restores(&changes, &|key| start.get(key).cloned());
                let mut env = start.clone();
                for change in &changes {
                    env.insert(change.key.clone(), OsString::from(&change.value));
                }
                for restore in &restores {
                    match &restore.original {
                        Some(value) => env.insert(restore.key.clone(), value.clone()),
                        None => env.remove(&restore.key),
                    };
                }
                prop_assert_eq!(&env, &start);
                let keys: BTreeSet<&str> = changes.iter().map(|c| c.key.as_str()).collect();
                prop_assert_eq!(restores.len(), keys.len());
            }
        }
    }

    #[test]
    fn vendor_names() {
        assert_eq!(vendor_name(VENDOR_INTEL), "Intel");
        assert_eq!(vendor_name(VENDOR_VIRTIO), "virtio-gpu");
        assert_eq!(vendor_name(VENDOR_VMWARE), "VMware");
        assert_eq!(vendor_name(VENDOR_QXL), "QXL");
        assert_eq!(vendor_name(0x1234), "0x1234");
        assert!(is_virtual_gpu(VENDOR_QXL) && !is_virtual_gpu(VENDOR_NVIDIA));
        assert_eq!(parse_hex_u16("0x10de"), Some(VENDOR_NVIDIA));
        assert_eq!(parse_hex_u16("zz"), None);
    }

    /// An executable script standing in for `qrec` as a probe child (the
    /// real probe would load the VA plugin, which opens every render node).
    fn fake_child(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-qrec");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// VA H.264 encoders by name: the full one and the low-power one (the
    /// only one of Intel Arc and Meteor Lake), per node or plain; nothing
    /// else, not even their decoders or other codecs' encoders.
    #[test]
    fn va_h264_encoders_are_told_apart_by_name() {
        use VaH264Kind::{Full, LowPower};
        for (name, kind) in [
            ("vah264enc", Some(Full)),
            ("varenderD129h264enc", Some(Full)),
            ("vah264lpenc", Some(LowPower)),
            ("varenderD129h264lpenc", Some(LowPower)),
            ("varenderD130h264lpenc", Some(LowPower)),
            ("vah264dec", None),
            ("vah265enc", None),
            ("vah265lpenc", None),
            ("vaav1enc", None),
            ("vajpegenc", None),
            ("x264enc", None),
            ("openh264enc", None),
            ("nvh264enc", None),
            ("qsvh264enc", None),
            ("vaapih264enc", None),
            ("h264enc", None),
        ] {
            assert_eq!(va_h264_kind(name), kind, "{name}");
        }
    }

    #[test]
    fn probes_run_in_a_child_with_a_deadline() {
        let tmp = tempfile::tempdir().unwrap();
        // The probe is a fake node: no real device is ever named.
        let probe = Probe::H264Encoders {
            device: Some(tmp.path().join("renderD999").to_string_lossy().into_owned()),
        };
        assert_eq!(Probe::parse(&probe.env_value()), Some(probe.clone()));
        let nodeless = Probe::H264Encoders { device: None };
        assert_eq!(nodeless.env_value(), "h264-encoders");
        assert_eq!(Probe::parse("h264-encoders"), Some(nodeless));
        assert_eq!(Probe::parse("h264-encoders:"), None);
        assert_eq!(Probe::parse("va-h264-factory:/dev/dri/renderD129"), None);
        assert_eq!(Probe::parse("something-else:/x"), None);

        // The child sees the request and answers on stdout.
        let log = tmp.path().join("probe.log");
        let exe = fake_child(
            tmp.path(),
            r#"echo "probing $QREC_GPU_PROBE" >&2; echo noise; echo '{"factory":"varenderD129h264enc","lpFactory":"varenderD129h264lpenc","software":{"x264":false,"openh264":true}}'"#,
        );
        let answer = run_probe_child(&exe, &probe, Some(&log), PROBE_TIMEOUT).unwrap();
        assert_eq!(
            answer,
            ProbeAnswer {
                factory: Some("varenderD129h264enc".into()),
                lp_factory: Some("varenderD129h264lpenc".into()),
                software: Some(GstH264Caps {
                    x264: false,
                    openh264: true
                }),
                error: None,
            }
        );
        let logged = fs::read_to_string(&log).unwrap();
        assert!(logged.contains("probing h264-encoders:"), "{logged}");
        // An answer from before the low-power and software encoders.
        let exe = fake_child(tmp.path(), r#"echo '{"factory":"vah264enc"}'"#);
        let answer = run_probe_child(&exe, &probe, None, PROBE_TIMEOUT).unwrap();
        assert_eq!(
            (
                answer.factory.as_deref(),
                answer.lp_factory,
                answer.software
            ),
            (Some("vah264enc"), None, None)
        );

        let exe = fake_child(
            tmp.path(),
            r#"echo '{"factory":null,"error":"no VA"}'; exit 5"#,
        );
        let answer = run_probe_child(&exe, &probe, None, PROBE_TIMEOUT).unwrap();
        assert_eq!(
            (answer.factory, answer.error.as_deref()),
            (None, Some("no VA"))
        );

        let exe = fake_child(tmp.path(), "exit 3");
        let err = run_probe_child(&exe, &probe, None, PROBE_TIMEOUT).unwrap_err();
        assert!(err.contains("without an answer"), "{err}");

        // A hung child (and its own children) is killed at the deadline.
        let exe = fake_child(tmp.path(), "sleep 30 & sleep 30");
        let started = std::time::Instant::now();
        let err = run_probe_child(&exe, &probe, None, Duration::from_millis(200)).unwrap_err();
        assert!(err.contains("didn't finish"), "{err}");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );

        let missing = run_probe_child(&tmp.path().join("nope"), &probe, None, PROBE_TIMEOUT);
        assert!(missing.unwrap_err().contains("can't start the probe"));
    }

    /// One probe child, with the host's driver when it fits the node
    /// (else the node's), whatever it finds: never a second one with
    /// another driver, whose GStreamer would rescan the VA plugin and
    /// rewrite the registry the host shares (the plugin notes
    /// `LIBVA_DRIVER_NAME`), so the capabilities' GStreamer key would
    /// change at every start. NVIDIA is refused before any child.
    #[test]
    fn the_probe_child_runs_once_with_the_hosts_driver() {
        let tmp = tempfile::tempdir().unwrap();
        // The fake node's path is a file in the temp dir: no device.
        let path = tmp.path().join("renderD128");
        fs::write(&path, "").unwrap();
        let gpu = |vendor: u16, device_id: u16| RenderNode {
            path: path.to_string_lossy().into_owned(),
            vendor: Some(vendor),
            device_id: Some(device_id),
            driver: None,
        };
        let probe = Probe::H264Encoders {
            device: Some(path.to_string_lossy().into_owned()),
        };
        // GStreamer's registry as the fake child sees it: the driver of the
        // last scan, rewritten by a child that runs with another one.
        let registry = tmp.path().join("registry.bin");
        let log = tmp.path().join("probe.log");
        let exe = fake_child(
            tmp.path(),
            &format!(
                r#"echo "run $LIBVA_DRIVER_NAME" >&2
[ "$(cat '{registry}')" = "$LIBVA_DRIVER_NAME" ] || echo "$LIBVA_DRIVER_NAME" > '{registry}'
echo '{{"factory":null,"software":{{"x264":true,"openh264":false}}}}'"#,
                registry = registry.display()
            ),
        );
        let both = fake_drivers(&tmp.path().join("both"), &["iHD", "i965", "radeonsi"]);
        let run = |node: &RenderNode, inherited: Option<&str>| {
            let _ = fs::remove_file(&log);
            let answer = probe_node(
                &exe,
                &probe,
                Some(node),
                inherited,
                &both,
                Some(&log),
                PROBE_TIMEOUT,
            );
            let runs: Vec<String> = fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            (answer, runs)
        };

        // The host's driver, without a VA encoder (Kaby Lake's free iHD,
        // a Haswell's i965): one run, the registry left as the host wrote it.
        for (id, host) in [(0x5916, "iHD"), (0x0416, "i965"), (0x22b0, "i965")] {
            fs::write(&registry, format!("{host}\n")).unwrap();
            let before = fs::metadata(&registry).unwrap().modified().unwrap();
            let (answer, runs) = run(&gpu(VENDOR_INTEL, id), Some(host));
            let answer = answer.unwrap();
            assert_eq!(
                (answer.factory, answer.lp_factory, answer.error),
                (None, None, None)
            );
            assert_eq!(runs, [format!("run {host}")], "{id:#06x}");
            assert_eq!(fs::read_to_string(&registry).unwrap(), format!("{host}\n"));
            assert_eq!(fs::metadata(&registry).unwrap().modified().unwrap(), before);
        }
        // A host driver that doesn't fit: the node's (i965 on a Haswell or
        // a Cherry View by its PCI id, radeonsi on AMD), once.
        for (vendor, id, inherited, driver) in [
            (VENDOR_INTEL, 0x0416, Some("radeonsi"), "i965"),
            (VENDOR_INTEL, 0x22b0, None, "i965"),
            (VENDOR_AMD, 0x73df, Some("iHD"), "radeonsi"),
        ] {
            let (answer, runs) = run(&gpu(vendor, id), inherited);
            assert!(answer.is_ok());
            assert_eq!(runs, [format!("run {driver}")], "{id:#06x}");
        }
        // NVIDIA is never probed: no child at all.
        let (answer, runs) = run(&gpu(VENDOR_NVIDIA, 0x2db8), None);
        let err = answer.unwrap_err();
        assert!(err.contains("never probed"), "{err}");
        assert!(runs.is_empty());
    }
}
