//! [`hidden_area_mask`]: the triangles that cover the parts of an eye image the lenses never
//! show, for [`Scene::set_eye_mask`](crate::Scene::set_eye_mask).

use glam::Vec2;

/// The hidden-area mask of an eye image from a visibility test: the image is cut into a
/// `grid` x `grid` lattice of cells, and a cell is masked when `visible` is false at its four
/// corners, its centre and the midpoints of its edges, and at those points of its eight
/// neighbours (a one-cell margin, so that nothing visible is ever masked). `visible` takes
/// eye-texture coordinates (0,0 top-left, 1,1 bottom-right). Masked cells are merged into
/// horizontal runs; the result is a triangle list in clip space (y up).
///
/// With hmd-core's optics: `visible(uv)` = the uv turned into a viewing direction
/// (`Fov::uv_to_tangent`), then into a panel point for each colour channel
/// (`EyeOptics::tangent_to_panel`), and true when any channel's point is visible
/// (`EyeOptics::is_visible`).
pub fn hidden_area_mask(grid: u32, visible: impl Fn(Vec2) -> bool) -> Vec<Vec2> {
    let n = grid.max(2) as usize;
    let step = 1.0 / n as f32;
    // Visibility at half-cell resolution.
    let m = 2 * n + 1;
    let sample: Vec<bool> = (0..m * m).map(|i| visible(Vec2::new((i % m) as f32 * step * 0.5, (i / m) as f32 * step * 0.5))).collect();
    let cell_seen = |cx: usize, cy: usize| (0..3).any(|dy| (0..3).any(|dx| sample[(2 * cy + dy) * m + 2 * cx + dx]));
    let seen: Vec<bool> = (0..n * n).map(|i| cell_seen(i % n, i / n)).collect();
    let hidden = |cx: i64, cy: i64| {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (x, y) = (cx + dx, cy + dy);
                if x >= 0 && y >= 0 && (x as usize) < n && (y as usize) < n && seen[y as usize * n + x as usize] {
                    return false;
                }
            }
        }
        true
    };
    let mut triangles = Vec::new();
    for cy in 0..n {
        let mut cx = 0;
        while cx < n {
            if !hidden(cx as i64, cy as i64) {
                cx += 1;
                continue;
            }
            let start = cx;
            while cx < n && hidden(cx as i64, cy as i64) {
                cx += 1;
            }
            let to_clip = |u: f32, v: f32| Vec2::new(u * 2.0 - 1.0, 1.0 - v * 2.0);
            let (u0, u1, v0, v1) = (start as f32 * step, cx as f32 * step, cy as f32 * step, (cy + 1) as f32 * step);
            let (a, b, c, d) = (to_clip(u0, v0), to_clip(u1, v0), to_clip(u1, v1), to_clip(u0, v1));
            triangles.extend_from_slice(&[a, d, c, a, c, b]);
        }
    }
    triangles
}

/// The share of the image a mask covers.
pub fn mask_coverage(triangles: &[Vec2]) -> f32 {
    triangles.as_chunks::<3>().0.iter().map(|t| ((t[1] - t[0]).perp_dot(t[2] - t[0])).abs() * 0.5).sum::<f32>() / 4.0
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::{hidden_area_mask, mask_coverage};

    #[test]
    fn a_round_lens_masks_the_corners_only() {
        let visible = |uv: Vec2| uv.distance(Vec2::splat(0.5)) <= 0.5;
        let mask = hidden_area_mask(32, visible);
        let coverage = mask_coverage(&mask);
        // The corners outside the inscribed circle are 21.5 %; the one-cell margin keeps some.
        assert!(coverage > 0.08 && coverage < 0.215, "{coverage}");
        // No masked point is visible, even near the margin.
        for t in mask.as_chunks::<3>().0 {
            let centre = (t[0] + t[1] + t[2]) / 3.0;
            let uv = Vec2::new((centre.x + 1.0) * 0.5, (1.0 - centre.y) * 0.5);
            assert!(!visible(uv), "{uv}");
        }
        assert!(hidden_area_mask(16, |_| true).is_empty());
        assert!((mask_coverage(&hidden_area_mask(8, |_| false)) - 1.0).abs() < 1e-5);
    }
}
