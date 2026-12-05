//! Host tests of the water surface's mask and flow: the CPU twins of the shader's mask read and
//! edge fade, the surface's answers outside its mask, and the flow's wrapped offsets of the
//! detail ripples, the caustic net and the sheen. The browser version's tests of its renderer's
//! uniform packing (the new parts' bytes, the reflection environment's choice, the sun cascades'
//! numbers and pick against its model shader) belong with the scene's water renderer and are not
//! here.

use glam::{Vec2, Vec3};

use crate::water::water_mask::{coverage_opacity, edge_coverage, ellipse_distance, polygon_distance, shader_threshold};
use crate::water::water_math::{SHEEN_BAND_AXIS, caustic_flow, caustic_net, caustic_net_moved, detail_phases, detail_phases_flowing, detail_slope, detail_waves, mask_opacity, sheen_flow_rate, sheen_phases, sheen_phases_flowing};
use crate::water::{WaterCoverage, WaterMask, WaterMaskId, WaterSurface};

fn near(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn the_coverage_is_read_as_the_gpu_reads_it_bilinear_and_clamped() {
    let mut grid = WaterCoverage::new(4, 2);
    for (i, value) in [0.0, 0.2, 0.6, 1.0, 1.0, 0.6, 0.2, 0.0].iter().enumerate() {
        grid.set(i as u32 % 4, i as u32 / 4, *value);
    }
    // Stored as the byte the picture holds.
    assert_eq!(grid.cells()[1], 51);
    assert!(near(grid.get(1, 0), 51.0 / 255.0, 1e-7));
    // At a cell centre: the cell; between two centres: halfway; beyond the outer centres: held.
    assert!(near(grid.sample(Vec2::new(0.375, 0.25)), grid.get(1, 0), 1e-6));
    assert!(near(grid.sample(Vec2::new(0.25, 0.25)), 0.5 * (grid.get(0, 0) + grid.get(1, 0)), 1e-6));
    assert!(near(grid.sample(Vec2::new(0.0, 0.0)), grid.get(0, 0), 1e-6));
    assert!(near(grid.sample(Vec2::new(1.0, 1.0)), grid.get(3, 1), 1e-6));
    assert!(near(grid.sample(Vec2::new(-3.0, 0.25)), grid.get(0, 0), 1e-6));
    assert!(near(grid.sample(Vec2::new(0.125, 0.5)), 0.5 * (grid.get(0, 0) + grid.get(0, 1)), 1e-6));
    assert_eq!(grid.sample(Vec2::new(f32::NAN, 0.5)), 0.0);
    assert_eq!(WaterCoverage::new(0, 9999).columns(), 1);
    assert_eq!(WaterCoverage::new(0, 9999).rows(), WaterCoverage::MAX_CELLS);
}

#[test]
fn the_masks_edge_fades_smoothly_from_the_threshold_and_draws_nothing_below_it() {
    assert_eq!(mask_opacity(0.0, 0.0), None, "no coverage: nothing drawn");
    assert_eq!(mask_opacity(0.3, 0.3), None, "at the threshold: nothing drawn");
    assert_eq!(mask_opacity(f32::NAN, 0.0), None);
    assert_eq!(mask_opacity(1.0, 0.0), Some(1.0));
    assert_eq!(mask_opacity(1.0, 0.5), Some(1.0));
    assert!(near(mask_opacity(0.5, 0.0).expect("drawn"), 0.5, 1e-6), "half coverage, half opacity");
    // Continuous from 0 just above the threshold, rising, no step.
    for threshold in [0.0, 0.25, 0.9] {
        let mut previous = 0.0;
        for i in 1..=200 {
            let c = threshold + (1.0 - threshold) * i as f32 / 200.0;
            let o = mask_opacity(c, threshold).expect("drawn");
            assert!(o >= previous - 1e-6 && o - previous < 0.02, "{threshold} {c}");
            previous = o;
        }
        assert!(mask_opacity(threshold + 1e-4, threshold).expect("drawn") < 1e-3);
    }
}

#[test]
fn ellipse_and_outline_coverage_are_water_inside_none_outside_and_half_on_the_line() {
    // Distances in cells.
    assert!(near(ellipse_distance(Vec2::new(5.0, 0.0), Vec2::new(4.0, 2.0)), 1.0, 1e-5));
    assert!(near(ellipse_distance(Vec2::new(0.0, 1.0), Vec2::new(4.0, 2.0)), -1.0, 1e-5));
    assert!(near(ellipse_distance(Vec2::new(3.0, 4.0), Vec2::splat(2.0)), 3.0, 1e-5), "a circle exactly");
    assert!(ellipse_distance(Vec2::ZERO, Vec2::new(4.0, 2.0)) < 0.0);
    let square = [Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(4.0, 4.0), Vec2::new(0.0, 4.0)];
    assert!(near(polygon_distance(Vec2::new(2.0, 1.0), &square), -1.0, 1e-6));
    assert!(near(polygon_distance(Vec2::new(6.0, 2.0), &square), 2.0, 1e-6));
    let reversed: Vec<Vec2> = square.iter().rev().copied().collect();
    assert_eq!(polygon_distance(Vec2::new(2.0, 1.0), &reversed), polygon_distance(Vec2::new(2.0, 1.0), &square), "either way round");
    assert_eq!(edge_coverage(0.0, 4.0), 0.5);
    assert_eq!(edge_coverage(-2.0, 4.0), 1.0);
    assert_eq!(edge_coverage(2.0, 4.0), 0.0);
    assert_eq!((edge_coverage(-0.1, 0.0), edge_coverage(0.1, 0.0)), (1.0, 0.0), "no feather: a hard edge");
    // A round pool: water in the middle, none in the corners, its fade ending at the edges.
    let pool = WaterCoverage::ellipse(64, 64, 4.0);
    assert_eq!(pool.sample(Vec2::splat(0.5)), 1.0);
    for corner in [Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::ONE, Vec2::new(0.0, 1.0), Vec2::new(0.1, 0.1)] {
        assert_eq!(pool.sample(corner), 0.0, "{corner:?}");
    }
    // The fade ends at the rectangle's edge: the edge cell's centre (half a cell in) is 1.5 cells
    // outside the outline, 2 cells in from the edge.
    assert!(near(pool.get(0, 32), 0.5 - 1.5 / 4.0, 3e-3), "{}", pool.get(0, 32));
    assert!(near(pool.sample(Vec2::new(2.0 / 64.0, 0.5)), 0.5, 0.01), "half on the outline");
    assert_eq!(pool.sample(Vec2::new(0.1, 0.5)), 1.0);
    // A pond's outline (an L shape): water inside, none in the notch.
    let outline = [Vec2::new(0.1, 0.1), Vec2::new(0.9, 0.1), Vec2::new(0.9, 0.5), Vec2::new(0.5, 0.5), Vec2::new(0.5, 0.9), Vec2::new(0.1, 0.9)];
    let pond = WaterCoverage::polygon(80, 80, &outline, 2.0);
    assert_eq!(pond.sample(Vec2::new(0.3, 0.3)), 1.0);
    assert_eq!(pond.sample(Vec2::new(0.75, 0.75)), 0.0, "the notch");
    assert!(near(pond.sample(Vec2::new(0.1, 0.3)), 0.5, 0.05), "half on the outline");
    assert!(WaterCoverage::polygon(8, 8, &outline[..2], 2.0).cells().iter().all(|c| *c == 0), "two corners: no water");
}

#[test]
fn the_surface_answers_outside_its_mask() {
    let coverage = WaterCoverage::ellipse(64, 64, 2.0);
    let surface = WaterSurface { center: Vec3::new(2.0, 0.5, -1.0), size: Vec2::new(8.0, 8.0), rotation: 0.3, ..WaterSurface::default() };
    // Without a mask: water over the whole rectangle, none off it.
    let corner = surface.to_world(Vec2::new(0.2, 0.2));
    assert_eq!(surface.opacity_at(corner.x, corner.z), 1.0);
    assert_eq!(surface.opacity_at(50.0, 50.0), 0.0);
    assert!(surface.field_point(corner + Vec3::Y * 5.0, Vec3::NEG_Y).is_some());
    // The mask's coordinates: (0, 0) at the corner of least local X and Z, (1, 1) opposite.
    assert!(surface.to_mask(surface.to_world(Vec2::ZERO)).distance(Vec2::ZERO) < 1e-5);
    assert!(surface.to_mask(surface.to_world(surface.size)).distance(Vec2::ONE) < 1e-5);
    assert!(surface.to_mask(surface.center).distance(Vec2::splat(0.5)) < 1e-6);
    // With a round mask (what opacity_at and field_point consult): no water in the corner, water
    // in the middle, the fade between; a mask without CPU coverage counts as water everywhere.
    let at = |world: Vec3, threshold: f32| coverage_opacity(Some(&coverage), threshold, surface.to_mask(world));
    assert_eq!(at(corner, 0.0), 0.0);
    assert_eq!(at(surface.center, 0.0), 1.0);
    let rim = surface.to_world(Vec2::new(0.5, 0.03) * surface.size);
    assert!(at(rim, 0.0) > 0.0 && at(rim, 0.0) < 1.0, "{}", at(rim, 0.0));
    assert_eq!(at(rim, 0.99), 0.0, "a high threshold cuts the rim off");
    assert_eq!(coverage_opacity(None, 0.5, Vec2::ZERO), 1.0);
    // The surface itself with that mask (named by an id, its coverage kept on the CPU): no field
    // point and no water in the corner, water in the middle; an application's texture as the mask
    // (no CPU coverage) counts as water everywhere on the rectangle.
    let masked = WaterSurface { mask: Some(WaterMask::of_coverage(WaterMaskId::from_bits(0), &coverage)), ..surface.clone() };
    assert!(masked.field_point(corner + Vec3::Y * 5.0, Vec3::NEG_Y).is_none());
    assert_eq!(masked.opacity_at(corner.x, corner.z), 0.0);
    assert_eq!(masked.opacity_at(surface.center.x, surface.center.z), 1.0);
    let textured = WaterSurface { mask: Some(WaterMask::of_texture(crate::TextureId::from_bits(5))), ..surface.clone() };
    assert_eq!(textured.opacity_at(corner.x, corner.z), 1.0);
    assert_eq!((shader_threshold(f32::NAN), shader_threshold(-1.0), shader_threshold(2.0)), (0.0, 0.0, 0.99));
}

#[test]
fn flow_carries_the_detail_ripples_exactly_and_keeps_their_phases_wrapped() {
    let waves = detail_waves(0.06, 0.35, 3);
    let flow = Vec2::new(1.2, -0.4);
    // The flowing pattern at p is the still pattern at p - flow * t.
    for t in [0.0, 1.5, 33.0] {
        let flowing = detail_phases_flowing(&waves, 0.4, flow, t);
        let still = detail_phases(&waves, 0.4, t);
        for p in [Vec2::new(0.3, 0.2), Vec2::new(-4.0, 7.0)] {
            let a = detail_slope(&waves, flowing, p, 0.001);
            let b = detail_slope(&waves, still, p - flow * t as f32, 0.001);
            assert!(a.distance(b) < 2e-4, "{t} {p:?}: {a:?} {b:?}");
        }
    }
    // Zero flow is the unflowing formula exactly.
    assert_eq!(detail_phases_flowing(&waves, 0.4, Vec2::ZERO, 1234.5), detail_phases(&waves, 0.4, 1234.5));
    // After hours: wrapped into 0..TAU and continuous from one frame to the next.
    for t in [3600.0 * 10.0, 3600.0 * 1000.0] {
        let now = detail_phases_flowing(&waves, 0.4, flow, t);
        let next = detail_phases_flowing(&waves, 0.4, flow, t + 1.0 / 60.0);
        for i in 0..4 {
            assert!((0.0..=std::f32::consts::TAU).contains(&now[i]));
            let step = (next[i] - now[i]).rem_euclid(std::f32::consts::TAU);
            let expected = ((waves[i].z as f64 * (0.4 + (waves[i].x * flow.x + waves[i].y * flow.y) as f64) / 60.0).rem_euclid(std::f64::consts::TAU)) as f32;
            assert!(near(step, expected, 2e-3) || near(step + std::f32::consts::TAU, expected, 2e-3) || near(step, expected + std::f32::consts::TAU, 2e-3), "{t} {i}: {step} vs {expected}");
        }
    }
}

#[test]
fn flow_carries_the_caustic_net_with_no_growing_number_and_no_jump() {
    let seed = 4;
    let flow = Vec2::new(0.9, 0.35);
    let scale = 1.4;
    // Zero flow: nothing moves.
    let still = caustic_flow(Vec2::ZERO, scale, 5000.0);
    assert_eq!((still.cells, still.fraction, still.shifts), ([0, 0], Vec2::ZERO, Vec2::ZERO));
    // Early on, where f32 is exact enough: the moved net at p is the unmoved net at p - offset.
    for t in [0.0, 0.7, 3.3, 11.0] {
        let moved = caustic_flow(flow, scale, t);
        assert!(moved.fraction.min_element() >= 0.0 && moved.fraction.max_element() < 1.0);
        assert!(moved.shifts.min_element() >= 0.0 && moved.shifts.max_element() <= std::f32::consts::TAU);
        for p in [Vec2::new(0.4, 0.7), Vec2::new(3.1, -2.2), Vec2::new(-5.5, 1.25)] {
            let net = caustic_net_moved(p - moved.fraction, 0.3, 1.1, moved.shifts, moved.cells, seed);
            let expected = caustic_net(p - flow * scale * t as f32, 0.3, 1.1, seed);
            assert!(near(net, expected, 2e-3), "{t} {p:?}: {net} vs {expected}");
        }
    }
    // After many hours: every number the shader gets stays small, and a frame's step is the net
    // carried by that step (no pop where the offset crosses a cell or wraps).
    for t in [3600.0 * 10.0, 3600.0 * 500.0] {
        for k in 0..40 {
            let t0 = t + k as f64 * 0.37;
            let a = caustic_flow(flow, scale, t0);
            let b = caustic_flow(flow, scale, t0 + 1.0 / 120.0);
            for p in [Vec2::new(0.4, 0.7), Vec2::new(3.1, -2.2)] {
                let nb = caustic_net_moved(p - b.fraction, 0.3, 1.1, b.shifts, b.cells, seed);
                // The same as the net carried by the small step from the earlier offset.
                let step = flow * scale / 120.0;
                let carried = caustic_net_moved(p - step - a.fraction, 0.3, 1.1, a.shifts, a.cells, seed);
                assert!(near(nb, carried, 3e-3), "{t0} {p:?}: {nb} vs {carried}");
            }
        }
    }
}

#[test]
fn flow_carries_the_sheens_bands_and_keeps_its_phase_wrapped() {
    let flow = Vec2::new(-0.6, 0.25);
    let scale = 0.35;
    let rate = sheen_flow_rate(flow, scale);
    let band = |p: Vec2, phase: f32| ((p.x as f64 * SHEEN_BAND_AXIS[0] + p.y as f64 * SHEEN_BAND_AXIS[1]) as f32 * scale + phase).sin();
    for t in [0.0, 2.0, 77.0] {
        let (_, flowing) = sheen_phases_flowing(t, 0.05, rate);
        let (_, still) = sheen_phases(t, 0.05);
        for p in [Vec2::new(1.0, 2.0), Vec2::new(-3.0, 0.5)] {
            assert!(near(band(p, flowing), band(p - flow * t as f32, still), 1e-3), "{t} {p:?}");
        }
    }
    assert_eq!(sheen_phases_flowing(999.0, 0.05, 0.0), sheen_phases(999.0, 0.05), "zero flow: exactly the still phases");
    let (drift, late) = sheen_phases_flowing(3600.0 * 200.0, 0.05, rate);
    assert!((0.0..=std::f32::consts::TAU).contains(&late) && (0.0..1.0).contains(&drift));
}

