//! Dropping a controller manager hands both controllers' LED rings back to them, at the
//! same time (`codebrix_hmd_wmr::controller::release`), on scripted Bluetooth controllers.
//!
//! Why this matters: a controller keeps following the last LED timesync it was sent after
//! the program that sent it has gone (OBSERVED: rings still lit, and still reporting the
//! old timesync, minutes later), so every program using the manager must release the rings
//! on its way out. The driver's default release (`reinit`) is the controller's start-up
//! sequence without the clock reset (re-initialise, quiesce/restart its tasks, status
//! reports on, motion sensor on), preceded by a last timesync at intensity 1 when this
//! program had taken the LEDs over; on the Samsung HMD Odyssey's controllers it returned
//! both rings to their own idle state, where the clock reset alone (`reset-sync`) left one
//! ring lit. Each release waits for the controller's replies (bounded by `RELEASE_BOUND`),
//! so the manager stops both controllers in parallel: one after the other the waits would
//! add up at every exit. The scripted links answer each firmware command after 100 ms, so
//! a serial release would put the two releases at least 200 ms apart.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_core::{Controller, Hand, HmdError, HmdResult, Pose};
use codebrix_hmd_tracking::controllers::{ControllerCandidate, ControllerManager, ControllerManagerConfig, ControllerPhase, ControllerSource};
use codebrix_hmd_wmr::controller::WmrController;
use codebrix_hmd_wmr::controller::protocol::{IMU_ON_COMMAND, STATUS_ENABLE_COMMAND, firmware as fw, firmware_command};
use codebrix_hmd_wmr::controller::release::{RELEASE_BOUND, set_release_reporter};
use codebrix_hmd_wmr::controller::testing::{FakeControllerLink, found_controller};

/// Two scripted controllers, left and right.
struct Scripted {
    links: [FakeControllerLink; 2],
}

impl ControllerSource for Scripted {
    fn enumerate(&self) -> HmdResult<Vec<ControllerCandidate>> {
        Ok([Hand::Left, Hand::Right]
            .into_iter()
            .map(|hand| ControllerCandidate { key: format!("{hand:?}"), hand: Some(hand), name: format!("scripted {hand:?}") })
            .collect())
    }

    fn open(&self, candidate: &ControllerCandidate) -> HmdResult<Box<dyn Controller>> {
        let hand = candidate.hand.ok_or_else(|| HmdError::NotFound("no hand".into()))?;
        Ok(Box::new(WmrController::with_link(&found_controller(hand), Box::new(self.links[hand.index()].clone()))))
    }
}

#[test]
fn dropping_the_manager_releases_both_controllers_at_once() {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&lines);
    set_release_reporter(Some(Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_string()))));
    // Each answers a firmware command 100 ms after it: one after the other, the second
    // release would start 200 ms or more after the first (two answered commands each).
    let links = [FakeControllerLink::new(Some(Duration::from_millis(100))), FakeControllerLink::new(Some(Duration::from_millis(100)))];
    let manager = ControllerManager::start(Arc::new(Scripted { links: links.clone() }), ControllerManagerConfig::default()).unwrap();
    let waited = Instant::now();
    loop {
        let frame = manager.snapshot(Instant::now(), &Pose::IDENTITY);
        if frame.iter().all(|v| v.as_ref().is_some_and(|v| v.phase == ControllerPhase::Tracking)) {
            break;
        }
        assert!(waited.elapsed() < Duration::from_secs(10), "the scripted controllers did not start: {frame:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    let before: Vec<usize> = links.iter().map(|l| l.state().writes.len()).collect();
    let dropping = Instant::now();
    drop(manager);
    let took = dropping.elapsed();
    let mut firsts = Vec::new();
    for (i, link) in links.iter().enumerate() {
        let s = link.state();
        let after: Vec<&(Instant, Vec<u8>)> = s.writes[before[i]..].iter().collect();
        // No LED sync was handed to these controllers: the default release (reinit) is the
        // start-up sequence without the clock reset, and no timesync.
        let expected = vec![
            firmware_command(fw::CMD_REINIT, 0, 0).to_vec(),
            firmware_command(fw::CMD_QUIESCE, 0xc1, 0x02).to_vec(),
            STATUS_ENABLE_COMMAND.to_vec(),
            IMU_ON_COMMAND.to_vec(),
        ];
        assert_eq!(after.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>(), expected, "controller {i}");
        firsts.push(after[0].0);
    }
    let apart = if firsts[0] > firsts[1] { firsts[0] - firsts[1] } else { firsts[1] - firsts[0] };
    assert!(apart < Duration::from_millis(60), "the two releases ran one after the other ({apart:?} apart)");
    assert!(took < RELEASE_BOUND + Duration::from_millis(400), "dropping the manager took {took:?}");
    let lines = lines.lock().unwrap().clone();
    set_release_reporter(None);
    for who in ["left controller: LEDs released (reinit", "right controller: LEDs released (reinit"] {
        assert!(lines.iter().any(|l| l.starts_with(who)), "{who} missing in {lines:?}");
    }
}
