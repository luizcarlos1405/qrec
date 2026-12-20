//! How the window draws, once it drew its first frame (A§8.10, G§3.13):
//! the log's "renderer: …" line and Copy report's "Renderer: …" (the
//! missing-dependencies page, `DoctorReport::to_text_with`).
//!
//! GSK's GL renderer made its context current to draw that frame and left
//! it so: GDK's current context says EGL or GLX (its type), OpenGL or
//! OpenGL ES and the version, and GL's strings name the GPU and the driver
//! (`gpu::current_gl_strings`, through the libepoxy GTK loaded). The Cairo
//! renderer says why: the user's `GSK_RENDERER=cairo`, else why GL is
//! unavailable, which GDK kept from GSK's own try. Nothing here creates a
//! GL context or opens a device.
//!
//! When GL draws in software (Mesa's llvmpipe or softpipe) on the Mesa EGL
//! Qrec pinned (`GpuReport::egl_pin`) beside an NVIDIA GPU, NVIDIA may be
//! rendering the desktop (X11 with PRIME output, for example): a warning
//! says so, with the way out, the user's own
//! `__EGL_VENDOR_LIBRARY_FILENAMES`, which Qrec leaves alone.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, gsk};
use qrec_shell::doctor::WindowRenderer;
use qrec_shell::gpu::{self, GlStrings, GpuReport};

thread_local! {
    /// The window's renderer, once it drew a frame (the first window's).
    static SEEN: RefCell<Option<WindowRenderer>> = const { RefCell::new(None) };
}

/// How the window draws, once it drew its first frame ([`start`]).
pub fn seen() -> Option<WindowRenderer> {
    SEEN.with(|seen| seen.borrow().clone())
}

/// After `window`'s next frame (its first, from `activate`), logs how it
/// was drawn and keeps it for Copy report ([`seen`]), once: the same
/// one-shot `after-paint` as `gpu_warmup::start`.
pub fn start(window: &gtk::Window) {
    let Some(clock) = window.frame_clock() else {
        tracing::debug!("renderer: the window has no frame clock yet; not logged");
        return;
    };
    let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
    let slot = Rc::clone(&handler);
    let weak = window.downgrade();
    let id = clock.connect_after_paint(crate::guarded!(
        "renderer: after the first frame",
        move |clock| {
            if let Some(id) = slot.borrow_mut().take() {
                clock.disconnect(id);
            }
            let Some(window) = weak.upgrade() else {
                return;
            };
            let drawn = describe(&window);
            let renderer = WindowRenderer {
                line: drawn.line(),
                warning: drawn.software_on_pinned_mesa(gpu::startup_report()),
            };
            tracing::info!("renderer: {}", renderer.line);
            if let Some(warning) = &renderer.warning {
                tracing::warn!("renderer: {warning}");
            }
            SEEN.with(|seen| {
                seen.borrow_mut().get_or_insert(renderer);
            });
        }
    ));
    *handler.borrow_mut() = Some(id);
    window.queue_draw();
}

/// How a window drew its frame.
#[derive(Debug, Clone, PartialEq)]
enum Drawn {
    /// GSK's GL renderer: its context's platform ("EGL", "GLX"), API and
    /// version, and GL's strings (none without libepoxy).
    Gl {
        platform: String,
        es: bool,
        version: (i32, i32),
        strings: Option<GlStrings>,
    },
    /// GSK's Cairo renderer, and why.
    Cairo(String),
    /// Vulkan, another renderer's type name, or why none says more.
    Other(String),
}

impl Drawn {
    /// "GL (EGL, OpenGL 4.6): <renderer>; <vendor>; <version>", "Cairo
    /// (<why>)", or the other's words.
    fn line(&self) -> String {
        match self {
            Drawn::Gl {
                platform,
                es,
                version: (major, minor),
                strings,
            } => {
                let api = if *es { "OpenGL ES" } else { "OpenGL" };
                let mut line = format!("GL ({platform}, {api} {major}.{minor})");
                if let Some(s) = strings {
                    line.push_str(&format!(": {}; {}; {}", s.renderer, s.vendor, s.version));
                }
                line
            }
            Drawn::Cairo(why) => format!("Cairo ({why})"),
            Drawn::Other(what) => what.clone(),
        }
    }

    /// The warning when GL draws in software (Mesa's llvmpipe or softpipe)
    /// through EGL while Qrec pinned EGL to Mesa beside an NVIDIA GPU
    /// (`startup`, this process's startup report): what that may mean, and
    /// the way out. Without NVIDIA (an AppImage's Mesa under Xvfb) there is
    /// nothing to say.
    fn software_on_pinned_mesa(&self, startup: Option<&GpuReport>) -> Option<String> {
        let Drawn::Gl {
            platform,
            strings: Some(strings),
            ..
        } = self
        else {
            return None;
        };
        let startup = startup?;
        let nvidia = startup
            .nodes
            .iter()
            .any(|node| node.vendor == Some(gpu::VENDOR_NVIDIA));
        if platform != "EGL" || !nvidia || startup.egl_pin().is_none() {
            return None;
        }
        let renderer = strings.renderer.to_ascii_lowercase();
        let software = ["llvmpipe", "softpipe"]
            .into_iter()
            .find(|name| renderer.contains(name))?;
        Some(format!(
            "the window draws in software ({software}) on the Mesa EGL Qrec chose: if an NVIDIA \
             GPU renders this desktop (X11 with PRIME output, for example), start Qrec with {} \
             set to NVIDIA's EGL vendor file (10_nvidia.json), which Qrec then leaves alone",
            gpu::EGL_VENDOR_FILES
        ))
    }
}

/// How `window` drew its last frame: GTK's main thread, after a frame.
fn describe(window: &gtk::Window) -> Drawn {
    let Some(renderer) = window.renderer() else {
        return Drawn::Other("no renderer".into());
    };
    if renderer.is::<gsk::CairoRenderer>() {
        return Drawn::Cairo(cairo_why(&WidgetExt::display(window)));
    }
    if renderer.is::<gsk::GLRenderer>() {
        return match gdk::GLContext::current() {
            Some(context) => Drawn::Gl {
                platform: gl_platform(context.type_().name()).to_owned(),
                es: context.uses_es(),
                version: context.version(),
                // SAFETY: GDK checked with EGL or GLX that this context is
                // current on this thread.
                strings: unsafe { gpu::current_gl_strings() },
            },
            None => Drawn::Other("GL (its context isn't current)".into()),
        };
    }
    // gsk4's `VulkanRenderer` needs a feature Qrec doesn't build with.
    Drawn::Other(match renderer.type_().name() {
        "GskVulkanRenderer" => "Vulkan".into(),
        other => other.into(),
    })
}

/// The window system a GDK GL context type works through.
fn gl_platform(context_type: &str) -> &str {
    match context_type {
        "GdkWaylandGLContext" | "GdkX11GLContextEGL" => "EGL",
        "GdkX11GLContextGLX" => "GLX",
        other => other,
    }
}

/// Why GSK drew with Cairo: the user's `GSK_RENDERER=cairo`, which skips
/// GL, else why GL is unavailable. GSK tried GL before it fell back to
/// Cairo, and GDK keeps that answer (`gdk_display_prepare_gl` tries once),
/// so asking again starts nothing; under `GDK_DISABLE=gl` GDK answers
/// without trying.
fn cairo_why(display: &gdk::Display) -> String {
    if let Some(value) = std::env::var_os(gpu::GSK_RENDERER)
        && value.to_string_lossy().eq_ignore_ascii_case("cairo")
    {
        return format!("{}={}", gpu::GSK_RENDERER, value.to_string_lossy());
    }
    match display.prepare_gl() {
        Err(e) => format!("GL unavailable: {}", e.message()),
        Ok(()) => "GTK's GL renderer didn't start".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESA: &str = "/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json";

    fn strings(vendor: &str, renderer: &str, version: &str) -> Option<GlStrings> {
        Some(GlStrings {
            vendor: vendor.into(),
            renderer: renderer.into(),
            version: version.into(),
        })
    }

    fn gl(platform: &str, renderer: &str) -> Drawn {
        Drawn::Gl {
            platform: platform.into(),
            es: false,
            version: (4, 5),
            strings: strings("Mesa", renderer, "4.5 (Core Profile) Mesa 26.3.2"),
        }
    }

    #[test]
    fn names_the_gl_platform() {
        assert_eq!(gl_platform("GdkWaylandGLContext"), "EGL");
        assert_eq!(gl_platform("GdkX11GLContextEGL"), "EGL");
        assert_eq!(gl_platform("GdkX11GLContextGLX"), "GLX");
        assert_eq!(gl_platform("GdkMacosGLContext"), "GdkMacosGLContext");
    }

    #[test]
    fn writes_one_line() {
        let intel = Drawn::Gl {
            platform: "EGL".into(),
            es: false,
            version: (4, 6),
            strings: strings(
                "Intel",
                "Mesa Intel(R) Graphics (ARL)",
                "4.6 (Core Profile) Mesa 26.3.2",
            ),
        };
        assert_eq!(
            intel.line(),
            "GL (EGL, OpenGL 4.6): Mesa Intel(R) Graphics (ARL); Intel; 4.6 (Core Profile) Mesa \
             26.3.2"
        );
        let gles = Drawn::Gl {
            platform: "EGL".into(),
            es: true,
            version: (3, 2),
            strings: None,
        };
        assert_eq!(gles.line(), "GL (EGL, OpenGL ES 3.2)");
        assert_eq!(
            Drawn::Cairo("GL unavailable: OpenGL support disabled via GDK_DISABLE".into()).line(),
            "Cairo (GL unavailable: OpenGL support disabled via GDK_DISABLE)"
        );
        assert_eq!(Drawn::Other("Vulkan".into()).line(), "Vulkan");
    }

    /// A startup report: the dev box's nodes (Intel's, then NVIDIA's, or
    /// Intel's alone) and its changes, applied.
    fn startup(nvidia: bool, changes: &[(&str, &str)]) -> GpuReport {
        let node = |n: u8, vendor: u16, driver: &str| gpu::RenderNode {
            path: format!("/dev/dri/renderD{n}"),
            vendor: Some(vendor),
            device_id: None,
            driver: Some(driver.into()),
        };
        let mut nodes = vec![node(128, gpu::VENDOR_INTEL, "xe")];
        if nvidia {
            nodes.push(node(129, gpu::VENDOR_NVIDIA, "nvidia"));
        }
        GpuReport {
            nodes,
            choice: None,
            changes: changes
                .iter()
                .map(|(key, value)| gpu::EnvChange {
                    key: (*key).into(),
                    value: (*value).into(),
                    previous: None,
                })
                .collect(),
            notes: Vec::new(),
            applied: true,
        }
    }

    /// Software GL through the Mesa EGL Qrec pinned beside NVIDIA warns,
    /// with the way out; a GPU, the user's own EGL choice, no NVIDIA, GLX,
    /// Cairo or no strings don't.
    #[test]
    fn warns_of_software_gl_on_the_mesa_egl_qrec_pinned() {
        let report = startup(
            true,
            &[(gpu::EGL_VENDOR_FILES, MESA), (gpu::GDK_DISABLE, "vulkan")],
        );
        let pinned = Some(&report);
        let llvmpipe = gl("EGL", "llvmpipe (LLVM 19.1.7, 256 bits)");
        assert_eq!(
            llvmpipe.software_on_pinned_mesa(pinned).as_deref(),
            Some(
                "the window draws in software (llvmpipe) on the Mesa EGL Qrec chose: if an \
                 NVIDIA GPU renders this desktop (X11 with PRIME output, for example), start \
                 Qrec with __EGL_VENDOR_LIBRARY_FILENAMES set to NVIDIA's EGL vendor file \
                 (10_nvidia.json), which Qrec then leaves alone"
            )
        );
        // The AppImage's Mesa has no llvmpipe; zink on lavapipe names it.
        for (renderer, software) in [
            ("softpipe", "(softpipe)"),
            (
                "zink Vulkan 1.4(llvmpipe (LLVM 19.1.7, 256 bits) (MESA_LLVMPIPE))",
                "(llvmpipe)",
            ),
        ] {
            let warning = gl("EGL", renderer).software_on_pinned_mesa(pinned);
            assert!(
                warning.as_deref().is_some_and(|w| w.contains(software)),
                "{renderer}: {warning:?}"
            );
        }
        // On a GPU, or through GLX (EGL's pin draws nothing there).
        for drawn in [
            gl("EGL", "Mesa Intel(R) Graphics (ARL)"),
            gl("GLX", "llvmpipe (LLVM 19.1.7, 256 bits)"),
            Drawn::Gl {
                platform: "EGL".into(),
                es: false,
                version: (4, 5),
                strings: None,
            },
            Drawn::Cairo("GSK_RENDERER=cairo".into()),
        ] {
            assert_eq!(drawn.software_on_pinned_mesa(pinned), None, "{drawn:?}");
        }
        // The user's EGL choice (Qrec set none), no NVIDIA beside the pin
        // (an AppImage under Xvfb), nothing applied, no report.
        let users = startup(true, &[(gpu::GDK_DISABLE, "vulkan")]);
        let alone = startup(false, &[(gpu::EGL_VENDOR_FILES, MESA)]);
        let unapplied = GpuReport {
            applied: false,
            ..report.clone()
        };
        for report in [Some(&users), Some(&alone), Some(&unapplied), None] {
            assert_eq!(llvmpipe.software_on_pinned_mesa(report), None, "{report:?}");
        }
    }
}
