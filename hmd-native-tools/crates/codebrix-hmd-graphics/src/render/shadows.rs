//! Shadows: the sun's cascaded shadow maps, fitted to BOTH eyes, and the shadow maps of up to four
//! spotlights; [`ShadowSettings`] (off by default: no shadow pass runs and no shader samples a
//! map until they are switched on).
//!
//! THE STEREO SCHEME: shadow maps do not depend on the eye. They are rendered once per frame,
//! before the eye passes, and both eyes sample the same maps. The sun's cascades split the
//! distance from the point between the eyes; each cascade is a light-space square around the
//! bounding sphere of the UNION of both eyes' view slices for that distance range, its centre
//! snapped to whole texels of the map (so the shadows do not shimmer as the head moves), and
//! reaching far back towards the sun so that casters behind the view still cast into it.
//!
//! Casters are culled per shadow view (a cascade's box, a spotlight's cone), not by the eyes'
//! views: a tree behind the player still casts its shadow in front of them. Casters drawn
//! outside the animation distance stand in their rest pose, as they do in the eye passes.
//!
//! LAYERS of the one shadow-map array: 0-3 the cascades, 4-7 the shadowed spotlights (the ones
//! that matter most to the view among the lights with `casts_shadows`).

use glam::camera::rh::{proj::directx, view};
use glam::{Mat4, Vec3, Vec4};

use crate::bounds::Frustum;
use crate::settings::EyeCamera;

/// How shadows are drawn (C#: `SceneLighting.SunShadows` / `SpotShadows`, gathered in one
/// setting). Off by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    /// The sun casts shadows.
    pub sun: bool,
    /// The sun's cascades, 1 to 4 (more: sharper near shadows over the same distance, one more
    /// shadow pass each).
    pub sun_cascades: u32,
    /// How far from the eyes the sun's shadows reach, metres (beyond: lit, no shadow). Infinity
    /// (or anything not a positive number): as far as the region's farthest corner (rounded up
    /// in steps of about a fifth, at most 1000 m), or 30 m without a region.
    pub sun_distance: f32,
    /// The world box the sun's shadow covers (lowest, highest corner), or None for no bound:
    /// points outside it are not in the sun's shadow (casters outside still cast into it). With
    /// ONE cascade and a region, the single map covers the whole region (C#'s default); with more
    /// cascades they follow the eyes inside it. The reach never goes beyond the region.
    pub sun_region: Option<(Vec3, Vec3)>,
    /// How dark the sun's shadow is, 0 (none) to 1 (none of the sun's light; default).
    pub sun_strength: f32,
    /// Where the cascades are cut: 0 equal steps, 1 equal ratios (logarithmic), between a mix.
    pub split_weight: f32,
    /// The share of each cascade's depth, at its far end, over which it blends into the next
    /// (the last fades out towards the reach), 0 (a hard switch) to 0.5.
    pub cascade_blend: f32,
    /// Spotlights with `casts_shadows` cast shadows (at most four per frame).
    pub spots: bool,
    /// How dark the spotlights' shadows are, 0 to 1 (default 1).
    pub spot_strength: f32,
    /// The side of every shadow map in texels (512 to 4096).
    pub map_size: u32,
    /// The filtering of a shadow's edge: 1 (hard), 2 or 3 samples a side (each a filtered
    /// comparison: 3 gives the softest edge and costs nine samples a pixel).
    pub softness: u32,
    /// How far a receiving point is moved along its normal before the comparison, in texels of
    /// the map that covers it (against acne on slopes; larger: fewer artefacts, more light
    /// leaking at contact).
    pub normal_offset: f32,
}

impl Default for ShadowSettings {
    /// No shadows; when switched on: 3 cascades over 30 m without a region, full strength, a
    /// split weight of 0.6, no blend band, 2048 texels, 2 x 2 filtering, an offset of 1.5 texels.
    fn default() -> ShadowSettings {
        ShadowSettings {
            sun: false,
            sun_cascades: 3,
            sun_distance: 30.0,
            sun_region: None,
            sun_strength: 1.0,
            split_weight: 0.6,
            cascade_blend: 0.0,
            spots: false,
            spot_strength: 1.0,
            map_size: 2048,
            softness: 2,
            normal_offset: 1.5,
        }
    }
}

impl ShadowSettings {
    /// True when any shadow is drawn.
    pub fn any(&self) -> bool {
        self.sun || self.spots
    }

    pub(crate) fn cascades(&self) -> u32 {
        self.sun_cascades.clamp(1, 4)
    }

    pub(crate) fn size(&self) -> u32 {
        self.map_size.clamp(512, 4096)
    }

    /// The region, when it is a real box (every highest coordinate above the lowest).
    pub(crate) fn region(&self) -> Option<(Vec3, Vec3)> {
        self.sun_region.filter(|(lo, hi)| hi.cmpgt(*lo).all() && lo.is_finite() && hi.is_finite())
    }

    /// The reach of the sun's shadow from `center` (the point between the eyes), metres.
    pub(crate) fn reach(&self, center: Vec3) -> f32 {
        let region = self.region().map(|(lo, hi)| {
            let far = Vec3::new(if center.x - lo.x > hi.x - center.x { lo.x } else { hi.x }, if center.y - lo.y > hi.y - center.y { lo.y } else { hi.y }, if center.z - lo.z > hi.z - center.z { lo.z } else { hi.z });
            far.distance(center)
        });
        let wanted = if self.sun_distance.is_finite() && self.sun_distance > 0.0 {
            self.sun_distance
        } else {
            match region {
                // Rounded up in steps of about a fifth (a power of two), so that the cascades do
                // not change size while the head moves a little.
                Some(d) => {
                    let step = (d / 5.0).max(0.25).log2().ceil().exp2();
                    (d / step).ceil() * step
                }
                None => 30.0,
            }
        };
        let wanted = wanted.min(MAX_REACH);
        match region {
            Some(d) => wanted.min(d.max(1.0)),
            None => wanted,
        }
        .max(1.0)
    }
}

/// The farthest the sun's shadow reaches from the eyes, metres.
pub(crate) const MAX_REACH: f32 = 1000.0;

/// How far a pass reaches back towards the sun beyond a cascade's sphere, metres: casters up to
/// this far behind the view still cast into it.
const CASTER_REACH: f32 = 80.0;

/// The far distance of each cascade: the "practical" split (a mix of uniform and logarithmic,
/// `weight` on the logarithmic, 0 to 1) between `near` and `far`.
pub(crate) fn cascade_splits(near: f32, far: f32, count: u32, weight: f32) -> Vec<f32> {
    let lambda = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.6 };
    (1..=count)
        .map(|i| {
            let f = i as f32 / count as f32;
            lambda * near * (far / near).powf(f) + (1.0 - lambda) * (near + (far - near) * f)
        })
        .collect()
}

/// The world corners of an eye's view between view distances `d0` and `d1` (along the view's
/// forward axis): the eight corners of that slice.
pub(crate) fn slice_corners(eye: &EyeCamera, d0: f32, d1: f32) -> [Vec3; 8] {
    let inverse_projection = eye.projection.inverse();
    let inverse_view = eye.view.inverse();
    let mut out = [Vec3::ZERO; 8];
    let mut k = 0;
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        // A point on the near plane in view space, scaled to the view distances (view space looks
        // along -Z; the ray through it scales linearly with depth).
        let p = inverse_projection * Vec4::new(x, y, 0.0, 1.0);
        let p = p.truncate() / p.w;
        let scale = 1.0 / (-p.z).max(1e-6);
        for d in [d0, d1] {
            out[k] = inverse_view.transform_point3(p * scale * d);
            k += 1;
        }
    }
    out
}

/// One cascade: its light view-projection and the world size of one texel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cascade {
    pub(crate) matrix: Mat4,
    pub(crate) texel_world: f32,
    pub(crate) far: f32,
}

/// The cascades of the sun for both eyes: each fits the bounding sphere of both eyes' slices of
/// its distance range, centre snapped to the map's texels in light space. With one cascade and a
/// region, the one map fits the region's bounding sphere instead (its far distance unbounded).
pub(crate) fn sun_cascades(eyes: &[EyeCamera; 2], sun_direction: Vec3, settings: &ShadowSettings) -> Vec<Cascade> {
    let travel = sun_direction.normalize_or(Vec3::NEG_Y);
    let up = if travel.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let size = settings.size() as f32;
    let between = (eyes[0].position + eyes[1].position) * 0.5;
    let whole_region = if settings.cascades() == 1 { settings.region() } else { None };
    let splits = match whole_region {
        Some(_) => vec![f32::MAX],
        None => cascade_splits(0.1, settings.reach(between), settings.cascades(), settings.split_weight),
    };
    let mut near = 0.0;
    let mut out = Vec::new();
    for far in splits {
        let (center, radius) = match whole_region {
            Some((lo, hi)) => ((lo + hi) * 0.5, (hi - lo).length() * 0.5),
            None => {
                let mut points = Vec::with_capacity(16);
                for eye in eyes {
                    points.extend_from_slice(&slice_corners(eye, near, far));
                }
                let center = points.iter().copied().sum::<Vec3>() / points.len() as f32;
                (center, points.iter().map(|p| p.distance(center)).fold(0.0, f32::max))
            }
        };
        // The radius, rounded up to a 1/16 m step so that it does not change by slivers every
        // frame (a changing radius changes the texel size, which makes edges crawl).
        let radius = (radius * 16.0).ceil() / 16.0;
        let texel = 2.0 * radius / size;
        // Snap the centre to whole texels in a fixed light space (orientation only).
        let light = view::look_to_mat4(Vec3::ZERO, travel, up);
        let c = light.transform_point3(center);
        let snapped = Vec3::new((c.x / texel).floor() * texel, (c.y / texel).floor() * texel, c.z);
        let world_center = light.inverse().transform_point3(snapped);
        let eye = world_center - travel * (radius + CASTER_REACH);
        let look = view::look_to_mat4(eye, travel, up);
        let projection = directx::orthographic(-radius, radius, -radius, radius, 0.0, 2.0 * radius + CASTER_REACH);
        out.push(Cascade { matrix: projection * look, texel_world: texel, far });
        near = far;
    }
    out
}

/// A spotlight's shadow view: its view-projection (a cone wide enough for its outer angle,
/// reaching to its range), and the normal offset per metre of distance for the receivers.
pub(crate) fn spot_view(position: Vec3, direction: Vec3, outer_angle: f32, range: f32, map_size: u32, normal_offset: f32) -> (Mat4, f32) {
    let forward = direction.normalize_or(Vec3::NEG_Y);
    let up = if forward.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let fov = (2.0 * outer_angle).clamp(0.05, 3.0);
    let far = if range.is_finite() { range.max(0.2) } else { 200.0 };
    let look = view::look_to_mat4(position, forward, up);
    let projection = directx::perspective(fov, 1.0, 0.05, far);
    // One texel at distance d is 2 d tan(fov / 2) / size wide.
    let per_metre = 2.0 * (fov * 0.5).tan() / map_size as f32 * normal_offset;
    (projection * look, per_metre)
}

/// The volume a shadow view covers, for culling its casters.
pub(crate) fn view_volume(matrix: &Mat4) -> Frustum {
    Frustum::from_view_projection(matrix)
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use glam::camera::rh::{proj::directx, view};

    use super::{ShadowSettings, cascade_splits, slice_corners, spot_view, sun_cascades};
    use crate::settings::EyeCamera;

    fn eye(x: f32) -> EyeCamera {
        EyeCamera::new(view::look_at_mat4(Vec3::new(x, 1.6, 0.0), Vec3::new(x, 1.6, -1.0), Vec3::Y), directx::perspective(1.6, 0.9, 0.05, 400.0))
    }

    #[test]
    fn the_splits_grow_and_end_at_the_distance() {
        let s = cascade_splits(0.1, 30.0, 3, 0.6);
        assert_eq!(s.len(), 3);
        assert!(s[0] < s[1] && s[1] < s[2]);
        assert!((s[2] - 30.0).abs() < 1e-3);
        assert!(s[0] < 10.0, "the first cascade is shorter than a uniform third: {s:?}");
    }

    #[test]
    fn the_split_weight_moves_the_cuts() {
        let uniform = cascade_splits(0.1, 30.0, 3, 0.0);
        let logarithmic = cascade_splits(0.1, 30.0, 3, 1.0);
        assert!((uniform[0] - (0.1 + 29.9 / 3.0)).abs() < 1e-3, "{uniform:?}");
        assert!((logarithmic[0] - 0.1 * 300f32.powf(1.0 / 3.0)).abs() < 1e-3, "{logarithmic:?}");
        assert!((uniform[2] - 30.0).abs() < 1e-3 && (logarithmic[2] - 30.0).abs() < 1e-3);
    }

    #[test]
    fn the_reach_follows_the_region() {
        let mut s = ShadowSettings { sun: true, sun_distance: f32::INFINITY, ..ShadowSettings::default() };
        assert_eq!(s.reach(Vec3::ZERO), 30.0, "no region: 30 m");
        s.sun_region = Some((Vec3::splat(-10.0), Vec3::splat(10.0)));
        let corner = Vec3::splat(10.0).length();
        assert!((s.reach(Vec3::ZERO) - corner).abs() < 1e-3, "never beyond the region: {}", s.reach(Vec3::ZERO));
        s.sun_region = Some((Vec3::splat(-100.0), Vec3::splat(100.0)));
        let r = s.reach(Vec3::ZERO);
        assert!(r <= Vec3::splat(100.0).length() + 1e-3 && r > 150.0, "{r}");
        s.sun_distance = 20.0;
        assert_eq!(s.reach(Vec3::ZERO), 20.0, "a finite reach is kept");
        s.sun_region = Some((Vec3::splat(1.0), Vec3::splat(-1.0)));
        assert!(s.region().is_none(), "an empty box is no region");
    }

    #[test]
    fn one_cascade_with_a_region_covers_the_whole_region() {
        let eyes = [eye(-0.032), eye(0.032)];
        let settings = ShadowSettings { sun: true, sun_cascades: 1, sun_region: Some((Vec3::new(-20.0, -1.0, -30.0), Vec3::new(20.0, 10.0, 5.0))), ..ShadowSettings::default() };
        let cascades = sun_cascades(&eyes, Vec3::new(0.55, -0.8, 0.45), &settings);
        assert_eq!(cascades.len(), 1);
        for x in [-20.0, 20.0] {
            for y in [-1.0, 10.0] {
                for z in [-30.0, 5.0] {
                    let ndc = cascades[0].matrix.project_point3(Vec3::new(x, y, z));
                    assert!(ndc.x.abs() <= 1.0 + 1e-3 && ndc.y.abs() <= 1.0 + 1e-3 && (0.0..=1.0).contains(&ndc.z), "{ndc}");
                }
            }
        }
        assert!(cascades[0].far > 1e30);
    }

    #[test]
    fn a_slice_lies_between_its_distances_in_front_of_the_eye() {
        let e = eye(0.0);
        let corners = slice_corners(&e, 2.0, 5.0);
        for (k, c) in corners.iter().enumerate() {
            let depth = -c.z;
            let expected = if k % 2 == 0 { 2.0 } else { 5.0 };
            assert!((depth - expected).abs() < 1e-3, "{k}: {c}");
        }
    }

    #[test]
    fn every_cascade_holds_both_eyes_slices() {
        let eyes = [eye(-0.032), eye(0.032)];
        let settings = ShadowSettings { sun: true, ..ShadowSettings::default() };
        let cascades = sun_cascades(&eyes, Vec3::new(0.55, -0.8, 0.45), &settings);
        assert_eq!(cascades.len(), 3);
        let mut near = 0.0;
        for c in &cascades {
            for e in &eyes {
                for p in slice_corners(e, near, c.far) {
                    let clip = c.matrix * p.extend(1.0);
                    let ndc = clip.truncate() / clip.w;
                    assert!(ndc.x.abs() <= 1.0 + 1e-3 && ndc.y.abs() <= 1.0 + 1e-3 && (0.0..=1.0).contains(&ndc.z), "{ndc}");
                }
            }
            near = c.far;
        }
        assert!(cascades[0].texel_world < cascades[2].texel_world);
    }

    #[test]
    fn a_cascade_does_not_move_for_a_head_movement_smaller_than_a_texel() {
        let settings = ShadowSettings { sun: true, ..ShadowSettings::default() };
        let a = sun_cascades(&[eye(0.0), eye(0.064)], Vec3::new(0.55, -0.8, 0.45), &settings);
        let b = sun_cascades(&[eye(0.0001), eye(0.0641)], Vec3::new(0.55, -0.8, 0.45), &settings);
        // The snapped centre moves by whole texels or not at all: a world point lands on the same
        // place of the map, or exactly a texel away.
        let p = Vec3::new(1.0, 0.0, -5.0);
        let (pa, pb) = (a[1].matrix.project_point3(p), b[1].matrix.project_point3(p));
        let texels = (pa.truncate() - pb.truncate()) * settings.map_size as f32 * 0.5;
        assert!((texels.x - texels.x.round()).abs() < 1e-2 && (texels.y - texels.y.round()).abs() < 1e-2, "{texels}");
    }

    #[test]
    fn a_spot_view_sees_its_cone() {
        let (m, per_metre) = spot_view(Vec3::new(0.0, 3.0, 0.0), Vec3::NEG_Y, 0.4, 10.0, 1024, 1.5);
        let ndc = m.project_point3(Vec3::new(0.0, 0.0, 0.0));
        assert!(ndc.x.abs() < 1e-4 && ndc.y.abs() < 1e-4 && (0.0..1.0).contains(&ndc.z));
        assert!(per_metre > 0.0 && per_metre < 0.01);
    }
}
