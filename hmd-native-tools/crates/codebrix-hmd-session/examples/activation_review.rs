//! Review images of the runtime's activation flow and menu, drawn by a HEADLESS session with
//! a GPU exactly as a wearer would see them (both eyes side by side), to be looked at by eye.
//!
//!   cargo run --release --offline -p codebrix-hmd-session --example activation_review -- \
//!       --profile PROFILE.json [--synthetic-optics]
//!
//! The PNG files go to the captures folder (`$CODEBRIX_HMD_CAPTURES`, else the per-user one),
//! subfolder `activation-review-session/`. With the headset profile's own optics (the default),
//! the stored calibration of one such headset must be in the captures folder
//! (`PROFILE-ID-calibration.json`, see `codebrix_hmd_runtime::offscreen::stored_optics`).
//!
//! The script walks through these states: both controllers parked with displaced camera ghosts;
//! the right lined up (ready cue); the left's tap refused (central hint); both links lost; the
//! right back and parked with the left still lost. Then the menu (opened by a held MENU button,
//! the ForestGame sample's entries, QUIT pointed at by the right controller's ray), and REALIGN in
//! progress. The ghosts, the readiness and the refusals
//! are scripted here (live they come from the cameras); everything else is the runtime's own
//! drawing.

use codebrix_hmd_session::codebrix_hmd_runtime::codebrix_hmd_core::glam::{Quat, Vec3};
use codebrix_hmd_session::codebrix_hmd_runtime::codebrix_hmd_core::{ButtonSet, ControllerButton, Hand, Pose};
use codebrix_hmd_session::codebrix_hmd_runtime::menu::{RECENTRE, REALIGN, RESUME};
use codebrix_hmd_session::codebrix_hmd_runtime::offscreen::{ScriptedFrame, ScriptedHand};
use codebrix_hmd_session::codebrix_hmd_runtime::{HandStatus, MenuEntry, png};
use codebrix_hmd_session::{Command, HeadlessOptics, HeadlessOptions, Session};

/// The head (room coordinates): seated height, looking ahead.
const HEAD: Vec3 = Vec3::new(0.0, 1.2, 0.0);

/// The parked picture of `hand` for a head looking ahead (as `codebrix_hmd_tracking::controllers`
/// places it: 22 cm to the side, 22 cm below, 50 cm ahead, tipped up 10 degrees).
fn parked(hand: Hand) -> Pose {
    let side = if hand == Hand::Left { -1.0 } else { 1.0 };
    Pose::new(Quat::from_rotation_x(10f32.to_radians()), HEAD + Vec3::new(0.22 * side, -0.22, -0.5))
}

/// The activation script, hand by hand: the right controller lines up at 1.5 s, the left's menu
/// tap at 2.1 s is refused, both links are lost at 5 s, the right comes back at 7 s.
fn activation_hand(hand: Hand, time: f64) -> ScriptedHand {
    let lost = match hand {
        Hand::Left => time >= 5.0,
        Hand::Right => (5.0..7.0).contains(&time),
    };
    if lost {
        return ScriptedHand::ABSENT;
    }
    let p = parked(hand);
    let displaced = match hand {
        // The left: low, near and turned in, as a controller held anyhow.
        Hand::Left => Pose::new(Quat::from_rotation_y(-0.45) * Quat::from_rotation_x(-0.25), p.position + Vec3::new(0.07, -0.12, 0.12)),
        // The right: further in and nearer, toed in.
        Hand::Right => Pose::new(Quat::from_rotation_y(0.37) * p.orientation, p.position + Vec3::new(-0.10, 0.02, 0.13)),
    };
    let aligned = hand == Hand::Right && time >= 1.5;
    let ghost = if aligned { Pose::new(p.orientation, p.position + Vec3::new(0.006, 0.004, -0.005)) } else { displaced };
    let tap = hand == Hand::Left && (2.1..2.2).contains(&time);
    let aligned = aligned && time < 5.0;
    ScriptedHand {
        status: HandStatus::Parked,
        pose_room: Some(p),
        buttons: ButtonSet::EMPTY.with(ControllerButton::Menu, tap),
        tap_ready: aligned,
        ghost: Some((ghost, 1.0)),
        refuse_tap: (hand == Hand::Left).then(|| "bring it closer".to_string()),
        ..ScriptedHand::ABSENT
    }
}

fn frame(hands: [ScriptedHand; 2]) -> ScriptedFrame {
    ScriptedFrame { hands, ..ScriptedFrame::head(Pose::new(Quat::IDENTITY, HEAD)) }
}

fn save(session: &Session, dir: &std::path::Path, name: &str, note: &str) -> Result<(), String> {
    let (w, h, rgba) = session.capture_eyes(2).map_err(|e| e.to_string())?;
    let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let path = dir.join(format!("{name}.png"));
    std::fs::write(&path, png::encode_rgb(w, h, &rgb)).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{}: {note}", path.display());
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let profile_path = args.iter().position(|a| a == "--profile").and_then(|i| args.get(i + 1)).ok_or("usage: activation_review --profile PROFILE.json [--synthetic-optics]")?;
    let profile = std::fs::read_to_string(profile_path).map_err(|e| format!("{profile_path}: {e}"))?;
    let optics = if args.iter().any(|a| a == "--synthetic-optics") { HeadlessOptics::Synthetic } else { HeadlessOptics::Profile };
    let dir = codebrix_hmd_session::codebrix_hmd_runtime::offscreen::captures_dir().join("activation-review-session");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let session = Session::open_headless(HeadlessOptions { gpu: true, optics, ..HeadlessOptions::default() }, Some(&profile)).map_err(|e| e.to_string())?;
    println!("GPU: {}", session.info().gpu_name);
    // The ForestGame sample's menu entries and title.
    session
        .command(Command::Menu {
            entries: vec![
                MenuEntry::built_in(RESUME).unwrap(),
                MenuEntry::built_in(REALIGN).unwrap(),
                MenuEntry::built_in(RECENTRE).unwrap(),
                MenuEntry::new(0, "RESTART"),
                MenuEntry::new(1, "QUIT"),
            ],
            title: "GAME MENU".into(),
            hint: "STICK OR POINT,\nTRIGGER: CHOOSE".into(),
        })
        .map_err(|e| e.to_string())?;
    // (The refusal hint flashes four times a second, on in even quarter seconds: 2.6 s is on.)
    let shots = [
        (1.0, "activation-1-ghosts-displaced", "both controllers parked, their camera ghosts (see-through, plate colours) displaced; the central prompt"),
        (2.0, "activation-2-right-ready", "the right ghost lined up with its parked picture: its arrow green and still; the central prompt"),
        (2.6, "activation-3-refusal-hint", "the left's menu tap refused: the large central hint LEFT: BRING IT CLOSER / THEN TAP MENU, its arrow red"),
        (6.5, "activation-4-both-lost", "both controllers' links lost: one plate, BOTH CONTROLLERS: CONNECTION LOST ..."),
        (12.0, "activation-5-left-lost-right-parked", "the right back and parked, the left still lost: one plate with the left's outage and the activation instruction"),
    ];
    let mut next = 0;
    let mut time = 0.0;
    while next < shots.len() {
        let f = session.step(&frame([activation_hand(Hand::Left, time), activation_hand(Hand::Right, time)])).map_err(|e| e.to_string())?;
        if f.time >= shots[next].0 {
            save(&session, &dir, shots[next].1, shots[next].2)?;
            next += 1;
        }
        time = f.time + 1.0 / 90.0;
    }
    // The menu: both controllers ready; the right holds MENU until the menu opens.
    let hand_at = |hand: Hand| HEAD + Vec3::new(if hand == Hand::Left { -0.2 } else { 0.2 }, -0.4, -0.3);
    let down = Quat::from_rotation_x(-0.9);
    let ready = |hand: Hand, orientation: Quat| ScriptedHand::ready(Pose::new(orientation, hand_at(hand)));
    let mut hands = [ready(Hand::Left, down), ready(Hand::Right, down)];
    // Both back and aligned; 8 s for the outage message to have been read and go.
    for _ in 0..720 {
        session.step(&frame(hands.clone())).map_err(|e| e.to_string())?;
    }
    hands[1].buttons = ButtonSet::EMPTY.with(ControllerButton::Menu, true);
    let mut ring_saved = false;
    loop {
        let f = session.step(&frame(hands.clone())).map_err(|e| e.to_string())?;
        if !ring_saved && f.hands[1].menu_hold_progress >= 0.5 {
            save(&session, &dir, "menu-1-hold-ring", "the right menu button held: the KEEP HOLDING ring half full")?;
            ring_saved = true;
        }
        if f.menu_open {
            break;
        }
    }
    hands[1].buttons = ButtonSet::EMPTY;
    for _ in 0..30 {
        session.step(&frame(hands.clone())).map_err(|e| e.to_string())?;
    }
    save(&session, &dir, "menu-2-open", "the menu open: GAME MENU, RESUME highlighted, the built-ins and the game's RESTART and QUIT; both rays pointing down")?;
    // Point the right controller at QUIT (2 m ahead, 1.16 m below eye level).
    let quit = HEAD + Vec3::new(0.0, 0.52 - 0.42 * 4.0, -2.0);
    let dir_to_quit = (quit - hand_at(Hand::Right)).normalize();
    hands[1] = ready(Hand::Right, Quat::from_rotation_arc(Vec3::NEG_Z, dir_to_quit));
    let mut highlighted = None;
    for _ in 0..30 {
        highlighted = session.step(&frame(hands.clone())).map_err(|e| e.to_string())?.menu_highlighted;
    }
    save(&session, &dir, "menu-3-quit-pointed", &format!("the right controller's ray on QUIT: highlighted entry id {highlighted:?}"))?;
    // REALIGN: point at it and pull the trigger; then the controllers are parked (live the
    // runtime parks them; here the script does) and the left is tapped back in.
    let realign = HEAD + Vec3::new(0.0, 0.52 - 0.42, -2.0);
    hands[1] = ready(Hand::Right, Quat::from_rotation_arc(Vec3::NEG_Z, (realign - hand_at(Hand::Right)).normalize()));
    for k in 0..20 {
        let f = session.step(&frame(hands.clone())).map_err(|e| e.to_string())?;
        if k == 19 {
            println!("pointing at REALIGN: highlighted {:?}", f.menu_highlighted);
        }
    }
    hands[1].trigger = 1.0;
    session.step(&frame(hands.clone())).map_err(|e| e.to_string())?;
    let mut realigning = false;
    for k in 0..200 {
        let left = if k < 120 { ScriptedHand { status: HandStatus::Parked, pose_room: Some(parked(Hand::Left)), ghost: Some((parked(Hand::Left), 1.0)), tap_ready: true, ..ScriptedHand::ABSENT } } else { ready(Hand::Left, down) };
        let right = ScriptedHand { status: HandStatus::Parked, pose_room: Some(parked(Hand::Right)), ghost: Some((Pose::new(Quat::from_rotation_y(0.3) * parked(Hand::Right).orientation, parked(Hand::Right).position + Vec3::new(-0.06, 0.0, 0.08)), 1.0)), ..ScriptedHand::ABSENT };
        let f = session.step(&frame([left, right])).map_err(|e| e.to_string())?;
        realigning |= f.realigning;
        if k == 150 {
            save(&session, &dir, "realign-in-progress", &format!("REALIGN chosen: the left aligned again, the right still parked with its ghost displaced; realigning {}", f.realigning))?;
        }
    }
    println!("realigning was reported: {realigning}");
    let events: Vec<String> = session.poll_events(usize::MAX).iter().filter(|e| e.kind != codebrix_hmd_session::EventKind::Log).map(|e| format!("{:?}({} {})", e.kind, e.hand, e.i0)).collect();
    println!("events: {}", events.join(", "));
    session.close().map_err(|e| e.to_string())
}
