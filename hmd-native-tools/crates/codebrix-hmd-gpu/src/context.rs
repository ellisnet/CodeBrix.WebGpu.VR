//! [`GpuContext`]: the device and queue every renderer of a VR session creates its resources on,
//! with the device's ONE uncaptured-error handler, and [`GpuContext::open_headless`] for
//! offscreen work (tests, scripted reviews, headless sessions with a GPU) when no headset display
//! has opened a device. The session layer (codebrix-hmd-session) makes the context of a live
//! session from the runtime's device and hands it to the 3D scene and the 2D drawings.
//!
//! The VR runtime owns the device: on the headset the display (codebrix-hmd-display) opens the
//! adapter for its DRM surface and requests the device with the optional features it can use
//! (timestamp queries and multiview, where the adapter has them; wgpu's default limits, with
//! the multiview view count raised to 2); offscreen the runtime opens one without a display. So, unlike a browser page, nothing here asks for an
//! adapter in the normal case: the context WRAPS the device it is handed
//! ([`GpuContext::from_device`]) and installs the error handler on it.

use std::fmt;
use std::sync::Arc;

use crate::errors::{ErrorHub, GpuErrorSubscription};

/// The `wgpu` device and queue the renderers draw with. Clone it to share it (between the
/// session's render thread and a model-loading thread, say): the clones are the same context,
/// and two contexts compare equal when they are the same one.
///
/// ERRORS: wgpu has ONE uncaptured-error handler and ONE device-lost callback per device. The
/// context installs both the first time a context is made for a device - and not again while any
/// context of that device lives, however many wrap it (once every context of a device has been
/// dropped, the next one installs them afresh) - and every reader SUBSCRIBES instead
/// ([`GpuContext::subscribe_errors`]): every subscription sees every error (see
/// [`GpuErrorSubscription`]). Never call `on_uncaptured_error` or `set_device_lost_callback` on
/// the device yourself: that would take the errors away from every subscription. The session
/// reads its subscription once per frame and turns each error into a graphics-error event.
#[derive(Clone)]
pub struct GpuContext {
    inner: Arc<Parts>,
}

struct Parts {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    errors: ErrorHub,
}

impl GpuContext {
    /// A context around the device and queue the runtime opened. `adapter_name` is what
    /// statistics and logs call the GPU (`wgpu::AdapterInfo::name`). The device's error handler
    /// is installed now if no context of this device installed it before (and shared if one did).
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: impl Into<String>) -> GpuContext {
        let errors = ErrorHub::for_device(&device);
        GpuContext { inner: Arc::new(Parts { device, queue, adapter_name: adapter_name.into(), errors }) }
    }

    /// Opens a device of its own, with no display, on the first Vulkan adapter (high-performance
    /// preferred) - for offscreen tests and reviews. `features` are requested where the adapter
    /// has them (the ones it lacks are left out; read [`GpuContext::features`]); the limits are
    /// wgpu's defaults, the ones the headset display requests too, so that what works here works
    /// on the headset. With `features` containing `MULTIVIEW`, the multiview view count is raised
    /// to 2 when the adapter allows it (as the display does).
    ///
    /// Err when the machine has no Vulkan adapter or the device cannot be opened: tests that need
    /// a GPU skip cleanly on that.
    pub fn open_headless(features: wgpu::Features) -> Result<GpuContext, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(descriptor);
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = block_on(instance.request_adapter(&options)).map_err(|e| format!("no GPU adapter: {e}"))?;
        let granted = adapter.features() & features;
        let mut limits = wgpu::Limits::default();
        if granted.contains(wgpu::Features::MULTIVIEW) {
            limits.max_multiview_view_count = adapter.limits().max_multiview_view_count.min(2);
        }
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("codebrix-hmd-gpu headless"),
            required_features: granted,
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| format!("GPU device: {e}"))?;
        Ok(GpuContext::from_device(device, queue, adapter.get_info().name))
    }

    /// A new reader of the device's uncaptured errors: it sees every error that arrives while it
    /// exists, independently of every other subscription (see [`GpuErrorSubscription`]).
    pub fn subscribe_errors(&self) -> GpuErrorSubscription {
        self.inner.errors.subscribe()
    }

    /// wgpu's reason for losing the device, once it is lost (a lost device draws nothing more:
    /// the session stops).
    pub fn lost_reason(&self) -> Option<String> {
        self.inner.errors.lost_reason()
    }

    /// True once the device is reported lost.
    pub fn is_lost(&self) -> bool {
        self.lost_reason().is_some()
    }

    /// The device every renderer creates its resources on.
    pub fn device(&self) -> &wgpu::Device {
        &self.inner.device
    }

    /// The device's queue.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.inner.queue
    }

    /// The GPU's name, as the adapter reports it.
    pub fn adapter_name(&self) -> &str {
        &self.inner.adapter_name
    }

    /// The optional features the device was opened with (renderers choose their variants by
    /// these: multiview, timestamp queries, ...).
    pub fn features(&self) -> wgpu::Features {
        self.inner.device.features()
    }

    /// The limits the device was opened with.
    pub fn limits(&self) -> wgpu::Limits {
        self.inner.device.limits()
    }

    /// Waits until the GPU has finished all submitted work (blocking: on native wgpu this
    /// replaces the browser's awaited promises - mapping a buffer, reading a texture back).
    pub fn wait_idle(&self) -> Result<(), String> {
        self.inner.device.poll(wgpu::PollType::wait_indefinitely()).map(|_| ()).map_err(|e| e.to_string())
    }
}

impl PartialEq for GpuContext {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl fmt::Debug for GpuContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuContext").field("adapter_name", &self.inner.adapter_name).finish_non_exhaustive()
    }
}

/// Drives a wgpu future to completion. On native wgpu, adapter and device requests are ready
/// at once (they never wait on an event loop), so polling with a no-op waker is enough.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod tests {
    use super::GpuContext;

    #[test]
    fn the_context_is_shared_between_threads() {
        fn send_and_sync<T: Send + Sync>() {}
        send_and_sync::<GpuContext>();
    }

    #[test]
    fn a_headless_context_opens_or_says_why_not() {
        match GpuContext::open_headless(wgpu::Features::TIMESTAMP_QUERY) {
            Ok(gpu) => {
                assert!(!gpu.adapter_name().is_empty());
                assert_eq!(gpu.clone(), gpu);
                assert!(!gpu.is_lost());
                gpu.wait_idle().unwrap();
            }
            Err(reason) => eprintln!("SKIPPED: no GPU here ({reason})"),
        }
    }

    #[test]
    fn the_last_context_of_a_device_lets_the_error_registry_forget_it() {
        match GpuContext::open_headless(wgpu::Features::empty()) {
            Ok(gpu) => {
                let device = gpu.device().clone();
                let clone = gpu.clone();
                let has = |d: &wgpu::Device| crate::errors::registered(d);
                assert!(has(&device), "a context's device is registered");
                drop(gpu);
                assert!(has(&device), "a clone of the context still holds the hub");
                drop(clone);
                assert!(!has(&device), "the last context gone, the registry forgets the device at once");
            }
            Err(reason) => eprintln!("SKIPPED: no GPU here ({reason})"),
        }
    }
}
