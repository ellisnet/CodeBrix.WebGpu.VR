//! The activation flow and the menu run through the offscreen runner without a GPU, as the
//! forest game's activation script and menu review drove them: what the central plate says,
//! what is drawn, and which events the application receives.

use super::*;
use crate::app::{App, EyeTargets};
use crate::menu::{MenuEntry, RESUME};
use crate::offscreen::{OffscreenOptions, OffscreenRunner, ScriptedFrame, ScriptedHand, Step};
use codebrix_hmd_core::glam::{Quat, Vec2};
use codebrix_hmd_core::{ButtonSet, ControllerButton};

/// Collects what reaches the application.
#[derive(Default)]
struct Probe {
    events: Vec<(f64, RuntimeEvent)>,
    menu_open: Vec<bool>,
    realigning: Vec<bool>,
    last_hands: Option<[crate::input::HandInput; 2]>,
}

impl App for Probe {
    fn init_gpu(&mut self, _gpu: &Gpu<'_>) {}

    fn update(&mut self, input: &FrameInput, _control: &mut Control) {
        self.events.extend(input.events.iter().map(|e| (input.time, e.clone())));
        self.menu_open.push(input.menu_open);
        self.realigning.push(input.realigning);
        self.last_hands = Some(input.hands);
    }

    fn render(&mut self, gpu: &Gpu<'_>, _targets: EyeTargets<'_>, _views: &[EyeView; 2]) -> wgpu::CommandBuffer {
        gpu.device.create_command_encoder(&Default::default()).finish()
    }
}

const HEAD: Vec3 = Vec3::new(0.0, 1.2, 0.0);

/// The parked picture of `hand` for a head looking ahead (as
/// `codebrix_hmd_tracking::controllers` places it).
fn parked(hand: Hand) -> Pose {
    let side = if hand == Hand::Left { -1.0 } else { 1.0 };
    Pose::new(Quat::from_rotation_x(10f32.to_radians()), HEAD + Vec3::new(0.22 * side, -0.22, -0.5))
}

fn runner(app: &mut Probe) -> OffscreenRunner {
    let options = OffscreenOptions { profile: Some(codebrix_hmd_profile::testing::odyssey_shared()), synthetic_optics: true, verbose: false, ..OffscreenOptions::default() };
    OffscreenRunner::new(app, &options).expect("no GPU, synthetic optics")
}

fn step(r: &mut OffscreenRunner, app: &mut Probe, control: &mut Control, frame: &ScriptedFrame) {
    let steps: Vec<Step> = r.step(app, frame, control, &mut |_, _, _| (Vec::new(), None)).unwrap();
    assert!(steps.is_empty());
}

/// The forest game's activation script (`activation_script.rs`), state by state: both
/// parked with displaced ghosts and the central instruction; the right lined up (ready);
/// the left's tap refused (its hint, flashing, pre-empts the plate); both links lost (one
/// outage message naming both); the right back and parked with the left still lost (both
/// messages on one plate).
#[test]
fn the_activation_script_shows_what_the_game_showed() {
    let mut app = Probe::default();
    let mut r = runner(&mut app);
    let mut control = Control::new(1.2);
    let hand = |h: Hand, time: f64| -> ScriptedHand {
        let lost = match h {
            Hand::Left => time >= 5.0,
            Hand::Right => (5.0..7.0).contains(&time),
        };
        if lost {
            return ScriptedHand::ABSENT;
        }
        let p = parked(h);
        let displaced = Pose::new(Quat::from_rotation_y(0.4), p.position + Vec3::new(0.05, -0.1, 0.1));
        let aligned = h == Hand::Right && (1.5..5.0).contains(&time);
        let tap = h == Hand::Left && (2.1..2.2).contains(&time);
        ScriptedHand {
            status: HandStatus::Parked,
            pose_room: Some(p),
            buttons: ButtonSet::EMPTY.with(ControllerButton::Menu, tap),
            tap_ready: aligned,
            ghost: Some((if aligned { p } else { displaced }, 1.0)),
            refuse_tap: (h == Hand::Left).then(|| "bring it closer".to_string()),
            ..ScriptedHand::ABSENT
        }
    };
    let mut seen: Vec<(f64, Option<String>, usize)> = Vec::new();
    while r.time() < 12.5 {
        let t = r.time();
        let frame = ScriptedFrame { hands: [hand(Hand::Left, t), hand(Hand::Right, t)], ..ScriptedFrame::head(Pose::new(Quat::IDENTITY, HEAD)) };
        step(&mut r, &mut app, &mut control, &frame);
        seen.push((t, r.interface().plate_text().map(String::from), r.interface().boxes().len()));
    }
    let at = |time: f64| seen.iter().rev().find(|(t, _, _)| *t <= time).cloned().unwrap();
    let instruction = "HOLD EACH CONTROLLER\nWHERE IT IS SHOWN,\nTHEN TAP MENU";
    assert_eq!(at(1.0).1.as_deref(), Some(instruction));
    // Two parked controllers (each 3 + letter + 4 hint boxes) and two ghosts.
    let parked_boxes = |h: Hand| 3 + draw::letter_count(h) + 4;
    let ghost_boxes = |h: Hand| 3 + draw::letter_count(h);
    assert_eq!(at(1.0).2, parked_boxes(Hand::Left) + parked_boxes(Hand::Right) + ghost_boxes(Hand::Left) + ghost_boxes(Hand::Right));
    // The refused tap (released at 2.2 s, judged after the settle time).
    let refused: Vec<&(f64, RuntimeEvent)> = app.events.iter().filter(|(_, e)| matches!(e, RuntimeEvent::TapRefused(Hand::Left, _, _))).collect();
    assert_eq!(refused.len(), 1);
    assert!(!app.events.iter().any(|(_, e)| matches!(e, RuntimeEvent::Aligned(_))));
    let hint = "LEFT: BRING IT CLOSER\nTHEN TAP MENU";
    assert_eq!(at(2.6).1.as_deref(), Some(hint), "the hint pre-empts the plate");
    assert_eq!(at(4.0).1.as_deref(), Some(hint));
    assert!(at(6.9).1.as_deref().is_some_and(|t| t.starts_with("BOTH CONTROLLERS: CONNECTION LOST\nRECONNECTING BY ITSELF")), "{:?}", at(6.9).1);
    let both = at(12.0).1.unwrap();
    assert!(both.starts_with("LEFT CONTROLLER: CONNECTION LOST") && both.ends_with(instruction), "{both}");
    assert_eq!(r.interface().plate_text().map(|t| t.lines().count()), Some(8), "two blocks: drawn at three quarters size");
}

/// The menu: a hold opens it (MenuOpened), the stick moves the highlight (MenuMoved), the
/// trigger chooses the application's entry (MenuChosen with its id, then MenuClosed);
/// while it is open taps close it instead of aligning; REALIGN asks for the controllers to
/// be parked and waits until they are aligned again.
#[test]
fn the_menu_is_driven_by_hold_stick_and_trigger_and_realign_waits_for_the_controllers() {
    let mut app = Probe::default();
    let mut r = runner(&mut app);
    let mut control = Control::new(1.6);
    control.menu.entries.push(MenuEntry::new(7, "RESTART"));
    control.menu.title = "GAME MENU".into();
    // (Pointing at the floor, so that no ray comes onto an entry: pointing is tested in
    // `crate::menu`.)
    let ready = |h: Hand| ScriptedHand::ready(Pose::new(Quat::from_rotation_x(-1.2), Vec3::new(if h == Hand::Left { -0.2 } else { 0.2 }, -0.4, -0.3)));
    let mut frame = ScriptedFrame { hands: [ready(Hand::Left), ready(Hand::Right)], ..ScriptedFrame::head(Pose::new(Quat::IDENTITY, Vec3::ZERO)) };
    let run = |r: &mut OffscreenRunner, app: &mut Probe, control: &mut Control, frame: &ScriptedFrame, seconds: f64| {
        let until = r.time() + seconds;
        while r.time() < until {
            step(r, app, control, frame);
        }
    };
    // Hold the right menu button 2.3 s: the ring fills, then the menu opens.
    frame.hands[1].buttons = ButtonSet::EMPTY.with(ControllerButton::Menu, true);
    run(&mut r, &mut app, &mut control, &frame, 2.3);
    frame.hands[1].buttons = ButtonSet::EMPTY;
    run(&mut r, &mut app, &mut control, &frame, 0.3);
    assert!(app.events.iter().any(|(_, e)| *e == RuntimeEvent::MenuOpened));
    assert!(*app.menu_open.last().unwrap());
    assert!(app.events.iter().all(|(_, e)| !matches!(e, RuntimeEvent::Aligned(_))), "a hold never aligns");
    // Stick down three times: REALIGN, RECENTRE, RESTART.
    for _ in 0..3 {
        frame.hands[0].thumbstick = Vec2::new(0.0, -1.0);
        run(&mut r, &mut app, &mut control, &frame, 0.1);
        frame.hands[0].thumbstick = Vec2::ZERO;
        run(&mut r, &mut app, &mut control, &frame, 0.1);
    }
    let moves: Vec<i32> = app.events.iter().filter_map(|(_, e)| if let RuntimeEvent::MenuMoved(id) = e { Some(*id) } else { None }).collect();
    assert_eq!(moves, vec![REALIGN, RECENTRE, 7]);
    frame.hands[1].trigger = 1.0;
    run(&mut r, &mut app, &mut control, &frame, 0.1);
    frame.hands[1].trigger = 0.0;
    let tail: Vec<RuntimeEvent> = app.events.iter().rev().take(2).rev().map(|(_, e)| e.clone()).collect();
    assert_eq!(tail, vec![RuntimeEvent::MenuChosen(7), RuntimeEvent::MenuClosed]);
    assert!(!*app.menu_open.last().unwrap());
    // Open again; a tap closes it and aligns nothing.
    frame.hands[0].buttons = ButtonSet::EMPTY.with(ControllerButton::Menu, true);
    run(&mut r, &mut app, &mut control, &frame, 2.3);
    frame.hands[0].buttons = ButtonSet::EMPTY;
    run(&mut r, &mut app, &mut control, &frame, 0.3);
    assert!(*app.menu_open.last().unwrap());
    assert_eq!(control.menu.entries[0].id, RESUME);
    frame.hands[0].buttons = ButtonSet::EMPTY.with(ControllerButton::Menu, true);
    run(&mut r, &mut app, &mut control, &frame, 0.2);
    frame.hands[0].buttons = ButtonSet::EMPTY;
    run(&mut r, &mut app, &mut control, &frame, 0.3);
    assert!(!*app.menu_open.last().unwrap());
    assert_eq!(app.events.last().map(|e| e.1.clone()), Some(RuntimeEvent::MenuClosed));
    assert!(app.events.iter().all(|(_, e)| !matches!(e, RuntimeEvent::Aligned(_))), "the tap went to the menu");
    // REALIGN: open, one down, trigger.
    frame.hands[0].buttons = ButtonSet::EMPTY.with(ControllerButton::Menu, true);
    run(&mut r, &mut app, &mut control, &frame, 2.3);
    frame.hands[0].buttons = ButtonSet::EMPTY;
    run(&mut r, &mut app, &mut control, &frame, 0.3);
    frame.hands[0].thumbstick = Vec2::new(0.0, -1.0);
    run(&mut r, &mut app, &mut control, &frame, 0.1);
    frame.hands[0].thumbstick = Vec2::ZERO;
    frame.hands[1].trigger = 1.0;
    run(&mut r, &mut app, &mut control, &frame, 0.05);
    frame.hands[1].trigger = 0.0;
    assert!(app.events.iter().any(|(_, e)| *e == RuntimeEvent::MenuChosen(REALIGN)));
    assert!(app.events.iter().any(|(_, e)| *e == RuntimeEvent::RealignStarted));
    // The controllers are parked (live the runtime parks them; here the script does), then
    // each tapped.
    frame.hands = [Hand::Left, Hand::Right].map(|h| ScriptedHand { status: HandStatus::Parked, pose_room: Some(parked(h)), ..ScriptedHand::ABSENT });
    run(&mut r, &mut app, &mut control, &frame, 0.5);
    assert!(*app.realigning.last().unwrap());
    assert_eq!(r.interface().plate_text(), Some("HOLD EACH CONTROLLER\nWHERE IT IS SHOWN,\nTHEN TAP MENU"));
    frame.hands[0] = ready(Hand::Left);
    run(&mut r, &mut app, &mut control, &frame, 0.5);
    assert!(*app.realigning.last().unwrap(), "the right is still parked");
    frame.hands[1] = ready(Hand::Right);
    run(&mut r, &mut app, &mut control, &frame, 0.5);
    assert!(!*app.realigning.last().unwrap());
    assert_eq!(app.events.iter().filter(|(_, e)| *e == RuntimeEvent::RealignFinished).count(), 1);
}

/// What the application turns off is not drawn - EXCEPT what a parked controller needs: its parked
/// picture, its ghost and the plate's instruction stay whatever the settings say (the rule:
/// alignment required but no ghost is not allowed). A controller in the hand is hidden.
#[test]
fn the_application_chooses_what_is_shown_but_never_hides_what_a_parked_controller_needs() {
    let mut app = Probe::default();
    let mut r = runner(&mut app);
    let mut control = Control::new(1.2);
    control.activation = ActivationSettings { show_controllers: false, show_ghosts: false, show_prompts: false, show_pointer_rays: false };
    let p = parked(Hand::Left);
    let frame = ScriptedFrame {
        hands: [ScriptedHand { status: HandStatus::Parked, pose_room: Some(p), ghost: Some((p, 1.0)), ..ScriptedHand::ABSENT }, ScriptedHand::ABSENT],
        ..ScriptedFrame::head(Pose::new(Quat::IDENTITY, HEAD))
    };
    for _ in 0..30 {
        step(&mut r, &mut app, &mut control, &frame);
    }
    assert_eq!(r.interface().boxes().len(), (3 + 2 + 4) + (3 + 2), "parked and ghost, drawn whatever the settings");
    assert!(r.interface().plate_text().is_some_and(|t| t.contains("TAP MENU")), "the instruction shows");
    // A controller in the hand (ready): hidden as the application asked.
    let ready = ScriptedFrame { hands: [ScriptedHand { status: HandStatus::Ready, pose_room: Some(p), ..ScriptedHand::ABSENT }, ScriptedHand::ABSENT], ..frame };
    for _ in 0..30 {
        step(&mut r, &mut app, &mut control, &ready);
    }
    assert!(r.interface().boxes().is_empty() && r.interface().boxes_under().is_empty());
    assert_eq!(r.interface().plate_text(), None);
    control.activation = ActivationSettings::default();
    control.vignette = 0.5;
    step(&mut r, &mut app, &mut control, &frame);
    assert_eq!(r.interface().boxes().len(), (3 + 2 + 4) + (3 + 2), "parked and ghost (over the fade)");
    assert_eq!(r.interface().boxes_under().len(), 4, "the vignette's four boards (under the fade)");
}

/// A parked controller the cameras judge but do not see (no ghost) for a moment: the plate says to
/// hold it up until its ghost shows; once seen, the usual instruction; without cameras (taps not
/// judged) the plate asks to point it straight ahead.
#[test]
fn a_parked_controller_without_a_ghost_gets_a_hint() {
    let mut app = Probe::default();
    let mut r = runner(&mut app);
    let mut control = Control::new(1.2);
    let p = parked(Hand::Right);
    let unseen = ScriptedFrame {
        hands: [ScriptedHand::ABSENT, ScriptedHand { status: HandStatus::Parked, pose_room: Some(p), ghost: None, ..ScriptedHand::ABSENT }],
        ..ScriptedFrame::head(Pose::new(Quat::IDENTITY, HEAD))
    };
    for _ in 0..(90 * 6) {
        step(&mut r, &mut app, &mut control, &unseen);
    }
    assert_eq!(r.interface().plate_text(), Some("HOLD THE RIGHT CONTROLLER UP\nIN FRONT OF YOU\nUNTIL ITS GHOST SHOWS"));
    let seen = ScriptedFrame { hands: [ScriptedHand::ABSENT, ScriptedHand { ghost: Some((p, 1.0)), ..unseen.hands[1].clone() }], ..unseen.clone() };
    for _ in 0..(90 * 6) {
        step(&mut r, &mut app, &mut control, &seen);
    }
    assert_eq!(r.interface().plate_text(), Some("HOLD EACH CONTROLLER\nWHERE IT IS SHOWN,\nTHEN TAP MENU"));
    control.taps_judged = false;
    for _ in 0..(90 * 6) {
        step(&mut r, &mut app, &mut control, &unseen);
    }
    assert_eq!(r.interface().plate_text(), Some("POINT EACH CONTROLLER\nSTRAIGHT AHEAD,\nTHEN TAP MENU"));
}

/// INPUTS ONLY: a connected controller (scripted parked, as one is when it connects) is ready at
/// once with its stick and buttons, has no pose, nothing of it is drawn, no prompt shows, a menu
/// tap aligns nothing, REALIGN is not in the menu and a realign is ignored; the menu still opens by
/// a hold and moves by the stick.
#[test]
fn inputs_only_controllers_need_no_alignment() {
    let mut app = Probe::default();
    let mut r = runner(&mut app);
    let mut control = Control::new(1.2);
    control.controller_use = crate::input::ControllerUse::InputsOnly;
    let p = parked(Hand::Left);
    let mut hand = ScriptedHand { status: HandStatus::Parked, pose_room: Some(p), ghost: Some((p, 1.0)), thumbstick: Vec2::new(0.0, 0.8), ..ScriptedHand::ABSENT };
    let frame = |h: &ScriptedHand| ScriptedFrame { hands: [h.clone(), ScriptedHand::ABSENT], ..ScriptedFrame::head(Pose::new(Quat::IDENTITY, HEAD)) };
    step(&mut r, &mut app, &mut control, &frame(&hand));
    // Seen by the application from the first frame: ready, its stick, no pose, no ghost.
    let h = app.last_hands.expect("a frame")[0];
    assert_eq!((h.status, h.pose_room, h.ghost, h.thumbstick), (HandStatus::Ready, None, None, Vec2::new(0.0, 0.8)));
    for _ in 0..30 {
        step(&mut r, &mut app, &mut control, &frame(&hand));
    }
    assert!(r.interface().boxes().is_empty() && r.interface().boxes_under().is_empty(), "nothing of the controller is drawn");
    assert_eq!(r.interface().plate_text(), None, "no prompt");
    // A menu tap: no alignment event.
    hand.buttons = ButtonSet::EMPTY.with(ControllerButton::Menu, true);
    step(&mut r, &mut app, &mut control, &frame(&hand));
    hand.buttons = ButtonSet::EMPTY;
    for _ in 0..30 {
        step(&mut r, &mut app, &mut control, &frame(&hand));
    }
    assert!(!app.events.iter().any(|(_, e)| matches!(e, RuntimeEvent::Aligned(_) | RuntimeEvent::TapRefused(..))), "a tap aligns nothing");
    // REALIGN is not offered, a realign is ignored.
    assert!(control.menu.entries.iter().all(|e| e.id != crate::menu::REALIGN));
    control.realign = true;
    step(&mut r, &mut app, &mut control, &frame(&hand));
    step(&mut r, &mut app, &mut control, &frame(&hand));
    assert!(!app.realigning.iter().any(|r| *r), "never realigning");
}
