//! The comfort vignette: four dark boards around the view that close in while the player
//! moves with the stick (and fully during a snap turn), so that artificial movement is
//! easier on the stomach. Drawn by the runtime with the activation flow, at the strength the
//! application sets each frame (`crate::Control::vignette`; the session layer sets it from
//! its native locomotion). Head-locked, under the application's fade.

use codebrix_hmd_core::Pose;
use codebrix_hmd_core::glam::Vec3;

use crate::boxes::{Instance, rotated_box, unlit};

/// The boards of a vignette of `strength` (0: none, 1: the strongest) for a head at `head`
/// (world): four near-black, unlit boards 0.4 m in front of the eyes, leaving an opening
/// that narrows from 1.15 to 0.6 times the board distance as the strength rises. Nothing
/// below a strength of 0.01.
pub fn vignette_boxes(head: &Pose, strength: f32, out: &mut Vec<Instance>) {
    if strength <= 0.01 {
        return;
    }
    let d = 0.4;
    let open = d * (1.15 - 0.55 * strength.min(1.0));
    let q = head.orientation;
    let at = |x: f32, y: f32| head.position + q * Vec3::new(x, y, -d);
    let big = 2.0;
    for (c, size) in [
        (at(-(open + big * 0.5), 0.0), Vec3::new(big, big * 2.0, 0.01)),
        (at(open + big * 0.5, 0.0), Vec3::new(big, big * 2.0, 0.01)),
        (at(0.0, open * 0.8 + big * 0.5), Vec3::new(big * 2.0, big, 0.01)),
        (at(0.0, -(open * 0.8 + big * 0.5)), Vec3::new(big * 2.0, big, 0.01)),
    ] {
        out.push(unlit(rotated_box(c, q, size, [0.02, 0.02, 0.02])));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vignette_closes_in_with_its_strength() {
        let head = Pose::IDENTITY;
        let mut none = Vec::new();
        vignette_boxes(&head, 0.0, &mut none);
        assert!(none.is_empty());
        let inner_edge = |s: f32| {
            let mut v = Vec::new();
            vignette_boxes(&head, s, &mut v);
            assert_eq!(v.len(), 4);
            // The right board's left edge.
            v[1].model.w_axis.x - 1.0
        };
        assert!(inner_edge(1.0) < inner_edge(0.3));
    }
}
