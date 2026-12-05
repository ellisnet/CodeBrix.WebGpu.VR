//! Creating the wgpu surface on the leased DRM connector.
//!
//! This is the crate's one use of wgpu API that the wgpu-native C API does not expose
//! (see "Exception" in the crate documentation). It stays private to this crate.

use crate::DisplayError;
use crate::lease::OutputLease;
use crate::output::ModeTimings;

/// The wgpu instance and the DRM surface created from it.
pub(crate) struct DrmSurface {
    /// Must be dropped before `instance` (field order) and before the lease (`HmdDisplay`,
    /// which holds both, sees to that).
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) instance: wgpu::Instance,
    /// The `refresh_rate` (millihertz) that the Vulkan driver accepted.
    pub(crate) refresh_millihertz: u32,
    /// Earlier refresh values that the driver did not offer, with the error text.
    pub(crate) rejected: Vec<(u32, String)>,
}

/// The refresh values (millihertz) to try, most likely first: the value computed from the
/// mode timings, its neighbours (drivers may round differently), and the integer rate.
pub(crate) fn refresh_candidates(mode: &ModeTimings) -> Vec<u32> {
    let exact = mode.refresh_millihertz();
    let mut all = vec![exact];
    for delta in [1u32, 2, 3] {
        all.push(exact.saturating_add(delta));
        all.push(exact.saturating_sub(delta));
    }
    all.push((mode.refresh_hz().round() as u32).saturating_mul(1000));
    let mut candidates = Vec::with_capacity(all.len());
    for c in all {
        if c != 0 && !candidates.contains(&c) {
            candidates.push(c);
        }
    }
    candidates
}

fn new_instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    desc.flags = wgpu::InstanceFlags::from_build_config().with_env();
    wgpu::Instance::new(desc)
}

/// Creates the DRM surface for the leased connector at the lease's mode.
///
/// No attempt touches the hardware state: creating the surface only looks up and acquires
/// the Vulkan display and its mode list; the mode set happens at the first present. (On the
/// development machine the value computed from the timings matched at the first attempt for
/// every mode of the headset.)
///
/// wgpu-hal matches the Vulkan display mode by width, height and `refresh_rate` exactly, so
/// each candidate refresh value is tried in turn. Every attempt uses a fresh wgpu instance:
/// a failed attempt has already acquired the display on its instance, and acquiring it a
/// second time on the same instance is refused by the driver (wgpu-hal would then panic,
/// because it unwraps that result).
pub(crate) fn create(lease: &OutputLease, plane: u32) -> Result<DrmSurface, DisplayError> {
    let mode = lease.mode();
    let mut rejected = Vec::new();
    for refresh in refresh_candidates(mode) {
        let instance = new_instance();
        let target = wgpu::SurfaceTargetUnsafe::Drm {
            fd: lease.raw_fd(),
            plane,
            connector_id: lease.connector_id(),
            width: mode.width,
            height: mode.height,
            refresh_rate: refresh,
        };
        // SAFETY: `fd` is the DRM master file descriptor of a live RandR lease that owns
        // exactly this connector and a free CRTC; the caller (`HmdDisplay`) keeps the lease,
        // and so the descriptor, open until after this surface and its instance are dropped.
        // `connector_id` is the kernel id of the leased connector as reported by the X server,
        // and `width`/`height`/`refresh_rate` describe one of that connector's modes; wgpu-hal
        // checks them against the Vulkan display's own mode list and returns an error if none
        // matches.
        match unsafe { instance.create_surface_unsafe(target) } {
            Ok(surface) => {
                return Ok(DrmSurface { surface, instance, refresh_millihertz: refresh, rejected });
            }
            Err(e) => {
                let text = e.to_string();
                if text.contains("suitable display mode") {
                    rejected.push((refresh, text));
                    continue;
                }
                return Err(DisplayError::Surface(text));
            }
        }
    }
    Err(DisplayError::Surface(format!(
        "the Vulkan driver offers no {}x{} mode at any of the refresh values tried ({})",
        mode.width,
        mode.height,
        rejected.iter().map(|(r, _)| r.to_string()).collect::<Vec<_>>().join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_start_exact_and_are_unique() {
        let mode = ModeTimings {
            id: 1,
            name: String::new(),
            width: 2880,
            height: 1600,
            dot_clock_hz: 449_600_000,
            hsync_start: 2994,
            hsync_end: 3026,
            htotal: 3076,
            hskew: 0,
            vsync_start: 1610,
            vsync_end: 1612,
            vtotal: 1624,
            flags: 0,
        };
        let c = refresh_candidates(&mode);
        assert_eq!(c[0], 90002);
        assert!(c.contains(&90000));
        let mut sorted = c.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), c.len());
    }
}
