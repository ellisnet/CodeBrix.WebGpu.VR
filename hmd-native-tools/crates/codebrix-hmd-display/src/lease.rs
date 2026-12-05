//! Leasing an output from the X server with RandR 1.6 CreateLease.

use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;

use crate::output::{ModeRequest, OutputDescription, OutputSelector, RandrConnection};
use crate::{DisplayError, ModeTimings};

/// A RandR output lease: a DRM master file descriptor that controls exactly one CRTC and
/// one connector, handed out by the X server while the desktop keeps running.
///
/// Dropping the lease closes the file descriptor and frees the lease (FreeLease with
/// terminate), then waits for the X server to confirm, so the output returns to the
/// X server's control.
pub struct OutputLease {
    randr: RandrConnection,
    lease_id: u32,
    fd: Option<OwnedFd>,
    output: OutputDescription,
    crtc: u32,
    connector_id: u32,
    mode: ModeTimings,
    released: bool,
}

impl OutputLease {
    /// Finds the output, picks a free CRTC and the mode, and leases CRTC + output.
    pub fn create(selector: &OutputSelector, mode: Option<&ModeRequest>) -> Result<Self, DisplayError> {
        let randr = RandrConnection::open()?;
        let (outputs, timestamp) = randr.outputs()?;
        let output = selector.pick(&outputs)?.clone();
        let connector_id = output.connector_id.ok_or_else(|| {
            DisplayError::NoConnectorId(format!("output {} has no CONNECTOR_ID property", output.name))
        })?;
        let mode = output.select_mode(mode)?.clone();
        let crtc = randr.free_crtc(&output, timestamp)?;

        let lease_id = randr.conn.generate_id()?;
        let reply = randr
            .conn
            .randr_create_lease(randr.root, lease_id, &[crtc], &[output.output_id])?
            .reply()
            .map_err(|e| DisplayError::Lease(format!("CreateLease for {} refused: {e}", output.name)))?;
        if reply.nfd != 1 {
            return Err(DisplayError::Lease(format!("CreateLease returned {} file descriptors", reply.nfd)));
        }
        Ok(Self {
            randr,
            lease_id,
            fd: Some(reply.master_fd),
            output,
            crtc,
            connector_id,
            mode,
            released: false,
        })
    }

    /// The raw DRM file descriptor of the lease. It stays valid until the lease is dropped.
    pub(crate) fn raw_fd(&self) -> RawFd {
        self.fd.as_ref().map_or(-1, AsRawFd::as_raw_fd)
    }

    /// Whether the lease's file descriptor is still an open DRM device in this process
    /// (checked through `/proc/self/fd`). Used to verify nothing else closed it.
    pub fn fd_is_open_drm_device(&self) -> bool {
        std::fs::read_link(format!("/proc/self/fd/{}", self.raw_fd()))
            .is_ok_and(|p| p.to_string_lossy().starts_with("/dev/dri/"))
    }

    /// The leased output.
    pub fn output(&self) -> &OutputDescription {
        &self.output
    }

    /// The kernel connector id of the leased output.
    pub fn connector_id(&self) -> u32 {
        self.connector_id
    }

    /// The RandR id of the leased CRTC.
    pub fn crtc(&self) -> u32 {
        self.crtc
    }

    /// The mode chosen for the panel.
    pub fn mode(&self) -> &ModeTimings {
        &self.mode
    }

    /// Closes the DRM file descriptor and frees the lease, waiting for the X server's answer.
    /// Called by `Drop`; calling it earlier reports errors instead of ignoring them.
    pub fn release(&mut self) -> Result<(), DisplayError> {
        if self.released {
            return Ok(());
        }
        self.released = true;
        drop(self.fd.take());
        self.randr.conn.randr_free_lease(self.lease_id, 1)?.check()?;
        // One more round trip so the server has processed everything before we go on.
        self.randr.conn.get_input_focus()?.reply()?;
        Ok(())
    }
}

impl Drop for OutputLease {
    fn drop(&mut self) {
        if let Err(e) = self.release() {
            eprintln!("codebrix-hmd-display: releasing the lease on {} failed: {e}", self.output.name);
        }
    }
}

/// Checks that an output can be leased right now by leasing it and freeing the lease again
/// at once, without any mode setting. Succeeds only if no other lease holds the output, so
/// after a display has been dropped it proves that its lease was really given back.
pub fn verify_output_leasable(selector: &OutputSelector) -> Result<(), DisplayError> {
    let mut lease = OutputLease::create(selector, None)?;
    lease.release()
}
