//! Watches the desktop while the headset is driven, to prove (or disprove) that the desktop
//! is undisturbed.
//!
//! Two independent records, both through the X server (no DRM access):
//! - every vblank of the CRTC under the root window (the laptop panel), via Present
//!   NotifyMSC: a gap or an irregular step in its UST/MSC means that CRTC stopped scanning
//!   out (a blink), whatever caused it;
//! - every RandR notification (CRTC, output, screen, lease changes): a CRTC change on a
//!   desktop CRTC means some X client (the desktop shell) reconfigured it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::present::{self, ConnectionExt as _};
use x11rb::protocol::randr::{self, ConnectionExt as _};

/// One vblank of the desktop CRTC as the X server reported it.
#[derive(Clone, Copy, Debug)]
pub struct Vblank {
    /// When the event arrived, ms after the run's time base.
    pub at_ms: f64,
    /// The server's timestamp of the vblank, microseconds.
    pub ust: u64,
    /// The CRTC's vblank counter.
    pub msc: u64,
}

/// What the watcher saw.
#[derive(Debug, Default)]
pub struct Report {
    /// All desktop vblanks, in order.
    pub vblanks: Vec<Vblank>,
    /// RandR notifications and errors, with their arrival time (ms after the time base).
    pub events: Vec<(f64, String)>,
}

/// A running watcher thread.
pub struct DesktopWatch {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Report>,
}

impl DesktopWatch {
    /// Starts watching; times are measured from `base`.
    pub fn start(base: Instant) -> Result<Self, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = conn.setup().roots[screen].root;
        let setup = || -> Result<(), Box<dyn std::error::Error>> {
            conn.randr_select_input(
                root,
                randr::NotifyMask::SCREEN_CHANGE
                    | randr::NotifyMask::CRTC_CHANGE
                    | randr::NotifyMask::OUTPUT_CHANGE
                    | randr::NotifyMask::OUTPUT_PROPERTY
                    | randr::NotifyMask::RESOURCE_CHANGE
                    | randr::NotifyMask::LEASE,
            )?
            .check()?;
            conn.present_query_version(1, 2)?.reply()?;
            let eid = conn.generate_id()?;
            conn.present_select_input(eid, root, present::EventMask::COMPLETE_NOTIFY)?.check()?;
            // Target MSC 0 completes at once and reports the current counter.
            conn.present_notify_msc(root, 0, 0, 0, 0)?;
            conn.flush()?;
            Ok(())
        };
        setup().map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let mut report = Report::default();
            let now = || base.elapsed().as_secs_f64() * 1000.0;
            let mut serial = 0u32;
            while !stop_thread.load(Ordering::Relaxed) {
                let event = match conn.poll_for_event() {
                    Ok(Some(e)) => e,
                    Ok(None) => {
                        std::thread::sleep(Duration::from_micros(500));
                        continue;
                    }
                    Err(e) => {
                        report.events.push((now(), format!("X connection error: {e}")));
                        break;
                    }
                };
                match event {
                    Event::PresentCompleteNotify(ev) => {
                        report.vblanks.push(Vblank { at_ms: now(), ust: ev.ust, msc: ev.msc });
                        serial = serial.wrapping_add(1);
                        let next = conn
                            .present_notify_msc(root, serial, ev.msc + 1, 0, 0)
                            .map(|_| ())
                            .and_then(|()| conn.flush());
                        if let Err(e) = next {
                            report.events.push((now(), format!("NotifyMSC failed: {e}")));
                            break;
                        }
                    }
                    Event::RandrNotify(ev) => {
                        let text = match ev.sub_code {
                            randr::Notify::CRTC_CHANGE => {
                                let c = ev.u.as_cc();
                                format!("RandR CrtcChange crtc {} mode {} {}x{}+{}+{}", c.crtc, c.mode, c.width, c.height, c.x, c.y)
                            }
                            randr::Notify::OUTPUT_CHANGE => {
                                let o = ev.u.as_oc();
                                format!("RandR OutputChange output {} crtc {} mode {} connection {:?}", o.output, o.crtc, o.mode, o.connection)
                            }
                            randr::Notify::OUTPUT_PROPERTY => {
                                let p = ev.u.as_op();
                                format!("RandR OutputProperty output {} atom {} status {:?}", p.output, p.atom, p.status)
                            }
                            randr::Notify::RESOURCE_CHANGE => "RandR ResourceChange".to_string(),
                            randr::Notify::LEASE => {
                                let l = ev.u.as_lc();
                                format!("RandR LeaseNotify lease 0x{:x} {}", l.lease, if l.created != 0 { "created" } else { "ended" })
                            }
                            other => format!("RandR notify {other:?}"),
                        };
                        report.events.push((now(), text));
                    }
                    Event::RandrScreenChangeNotify(ev) => {
                        report.events.push((now(), format!("RandR ScreenChangeNotify {}x{}", ev.width, ev.height)));
                    }
                    Event::Error(e) => report.events.push((now(), format!("X error {e:?}"))),
                    _ => {}
                }
            }
            report
        });
        Ok(Self { stop, thread })
    }

    /// Stops the watcher and returns what it saw.
    pub fn finish(self) -> Report {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}

/// Finds the places where the desktop CRTC's vblank record is not one event per period.
/// Each irregular step is classified: if the vblank counter advanced as far as the time
/// passed, the CRTC kept scanning out and only notifications were missed (the X server was
/// busy); if the counter advanced less than the time passed, the CRTC was stopped, which on
/// the laptop panel is a visible blink. Returns the usual period and (arrival ms, text).
pub fn vblank_anomalies(vblanks: &[Vblank]) -> (f64, Vec<(f64, String)>) {
    let mut steps: Vec<f64> = vblanks
        .windows(2)
        .filter(|w| w[1].msc == w[0].msc + 1)
        .map(|w| w[1].ust.wrapping_sub(w[0].ust) as f64 / 1000.0)
        .collect();
    if steps.is_empty() {
        return (0.0, Vec::new());
    }
    steps.sort_by(f64::total_cmp);
    let period = steps[steps.len() / 2];
    let anomalies = vblanks
        .windows(2)
        .filter_map(|w| {
            let dmsc = w[1].msc as i64 - w[0].msc as i64;
            let dust = w[1].ust as f64 / 1000.0 - w[0].ust as f64 / 1000.0;
            let regular = dmsc == 1 && (dust - period).abs() < 0.25 * period;
            if regular {
                return None;
            }
            let stopped_ms = dust - dmsc as f64 * period;
            let verdict = if stopped_ms.abs() < 0.5 * period {
                "scanout continuous, only notifications missed".to_string()
            } else {
                format!("CRTC STOPPED for about {stopped_ms:.0} ms (blink)")
            };
            Some((
                w[1].at_ms,
                format!("desktop vblank step: MSC +{dmsc}, UST +{dust:.2} ms: {verdict}"),
            ))
        })
        .collect();
    (period, anomalies)
}
