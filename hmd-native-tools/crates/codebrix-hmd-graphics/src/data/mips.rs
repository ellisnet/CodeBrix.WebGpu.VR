//! Mip chains made on the CPU for textures that arrive as one decoded level (model textures in a
//! CBMD blob, ground and material textures handed over as RGBA): a box filter in linear light for
//! colour textures, and alpha coverage kept for alpha-tested foliage, so that leaves do not thin
//! out with distance.

use crate::data::MipLevel;

/// sRGB-encoded byte to linear light.
fn srgb_to_linear(value: u8) -> f32 {
    let c = f32::from(value) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Linear light to an sRGB-encoded byte.
fn linear_to_srgb(value: f32) -> u8 {
    let c = value.clamp(0.0, 1.0);
    let encoded = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0 + 0.5) as u8
}

/// The share of texels whose alpha (scaled by `scale`) reaches `cutoff`.
fn coverage(pixels: &[u8], cutoff: f32, scale: f32) -> f32 {
    let count = pixels.len() / 4;
    if count == 0 {
        return 0.0;
    }
    let threshold = cutoff * 255.0;
    let above = pixels.as_chunks::<4>().0.iter().filter(|p| f32::from(p[3]) * scale >= threshold).count();
    above as f32 / count as f32
}

/// The scale for a level's alpha that brings its coverage at `cutoff` closest to `target`
/// (a binary search over the scale, as in Castaño's "alpha-tested mipmaps").
fn coverage_scale(pixels: &[u8], cutoff: f32, target: f32) -> f32 {
    let (mut low, mut high) = (0.0f32, 4.0f32);
    for _ in 0..16 {
        let middle = 0.5 * (low + high);
        if coverage(pixels, cutoff, middle) > target {
            high = middle;
        } else {
            low = middle;
        }
    }
    // The smallest scale found whose coverage is above the target.
    high
}

/// The whole mip chain of a level: each level the 2 x 2 box average of the one above (odd
/// sides: the last row or column counts once more); colour in linear light when `srgb`;
/// alpha rescaled per level to keep the coverage at `alpha_cutoff` when given.
pub(crate) fn mip_chain(base: &MipLevel, srgb: bool, alpha_cutoff: Option<f32>) -> Vec<MipLevel> {
    let mut chain = vec![base.clone()];
    let target = alpha_cutoff.map(|cutoff| coverage(&base.pixels, cutoff, 1.0));
    let to_linear: Vec<f32> = (0..=255u8).map(|v| if srgb { srgb_to_linear(v) } else { f32::from(v) / 255.0 }).collect();
    loop {
        let above = chain.last().expect("the chain starts with the base level");
        if above.width == 1 && above.height == 1 {
            break;
        }
        let (w, h) = ((above.width / 2).max(1), (above.height / 2).max(1));
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        let at = |x: u32, y: u32| ((y.min(above.height - 1) * above.width + x.min(above.width - 1)) * 4) as usize;
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (if above.width > 1 { 2 * x } else { 0 }, if above.height > 1 { 2 * y } else { 0 });
                let corners = [at(sx, sy), at(sx + 1, sy), at(sx, sy + 1), at(sx + 1, sy + 1)];
                for channel in 0..3 {
                    let sum: f32 = corners.iter().map(|&i| to_linear[above.pixels[i + channel] as usize]).sum();
                    let mean = sum * 0.25;
                    pixels.push(if srgb { linear_to_srgb(mean) } else { (mean * 255.0 + 0.5) as u8 });
                }
                let alpha: u32 = corners.iter().map(|&i| u32::from(above.pixels[i + 3])).sum();
                pixels.push(((alpha + 2) / 4) as u8);
            }
        }
        if let (Some(cutoff), Some(target)) = (alpha_cutoff, target) {
            let scale = coverage_scale(&pixels, cutoff, target);
            for texel in pixels.as_chunks_mut::<4>().0 {
                texel[3] = (f32::from(texel[3]) * scale).round().clamp(0.0, 255.0) as u8;
            }
        }
        chain.push(MipLevel { width: w, height: h, pixels });
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::{coverage, linear_to_srgb, mip_chain, srgb_to_linear};
    use crate::data::MipLevel;

    #[test]
    fn srgb_round_trips() {
        for v in [0u8, 1, 50, 128, 200, 255] {
            assert_eq!(linear_to_srgb(srgb_to_linear(v)), v);
        }
    }

    #[test]
    fn the_chain_goes_down_to_one_texel_and_averages_in_linear_light() {
        // A 4 x 2 checker of black and white: the linear average is 0.5, sRGB 188.
        let mut pixels = Vec::new();
        for i in 0..8 {
            let v = if i % 2 == 0 { 0 } else { 255 };
            pixels.extend_from_slice(&[v, v, v, 255]);
        }
        let chain = mip_chain(&MipLevel { width: 4, height: 2, pixels: pixels.clone() }, true, None);
        let sizes: Vec<(u32, u32)> = chain.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(sizes, vec![(4, 2), (2, 1), (1, 1)]);
        assert_eq!(chain[1].pixels[0], 188);
        let data = mip_chain(&MipLevel { width: 4, height: 2, pixels }, false, None);
        assert_eq!(data[1].pixels[0], 128);
    }

    #[test]
    fn alpha_tested_levels_keep_their_coverage() {
        // 16 x 16, a thin pattern: one texel in four solid. Plain averaging would leave alpha 64
        // everywhere below the 0.4 cutoff - the foliage would vanish at a distance.
        let mut pixels = Vec::new();
        for y in 0..16 {
            for x in 0..16 {
                let solid = x % 2 == 0 && y % 2 == 0;
                pixels.extend_from_slice(&[40, 120, 40, if solid { 255 } else { 0 }]);
            }
        }
        let base = MipLevel { width: 16, height: 16, pixels };
        let target = coverage(&base.pixels, 0.4, 1.0);
        let plain = mip_chain(&base, true, None);
        assert_eq!(coverage(&plain[1].pixels, 0.4, 1.0), 0.0);
        let kept = mip_chain(&base, true, Some(0.4));
        for level in &kept[1..] {
            assert!(coverage(&level.pixels, 0.4, 1.0) >= target * 0.99, "coverage {} of {}", coverage(&level.pixels, 0.4, 1.0), target);
        }
    }
}
