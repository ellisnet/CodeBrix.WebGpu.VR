//! Host tests of FONT VARIATIONS with Doto's variable file (`Doto-VariableFont_ROND,wght.ttf`, axes
//! ROND and wght) against the static instances the same family ships beside it
//! (`static/Doto-Black.ttf`, `static/Doto_Rounded-Black.ttf`, `static/Doto-Thin.ttf`; SIL Open Font
//! License 1.1; test assets only). A static instance is the designer's own export of one location,
//! so the variable font made at that location must give the same outlines and advances: that is
//! what proves the variation reaches the outlines (and so the rasteriser) and the advances (and so
//! shaping and layout), with numbers that do not come from this code.

use std::path::PathBuf;

use crate::text::{Font, FontVariation, ParagraphOptions, TextImageOptions, glyph_outline, layout_paragraph, rasterize_glyph, render_paragraph, shape_text, ShapingOptions};

fn asset(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts/Doto").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("the test font {} cannot be read: {e}", path.display()))
}

fn variable(variations: &[FontVariation]) -> Result<Font, String> {
    Font::from_collection_with_variations(asset("Doto-VariableFont_ROND,wght.ttf"), 0, variations)
}

fn wght(v: f32) -> FontVariation {
    FontVariation::new(*b"wght", v)
}

fn rond(v: f32) -> FontVariation {
    FontVariation::new(*b"ROND", v)
}

/// The total coverage of a glyph rasterised at 64 px.
fn ink(font: &Font, c: char) -> u64 {
    let g = font.glyph_for_char(c).unwrap();
    rasterize_glyph(font, g, 64.0, 0.0).coverage.iter().map(|v| u64::from(*v)).sum()
}

/// The outline's box of a character, font units.
fn bounds(font: &Font, c: char) -> [f32; 4] {
    let b = glyph_outline(font, font.glyph_for_char(c).unwrap()).bounds.unwrap();
    [b.min_x, b.min_y, b.max_x, b.max_y]
}

#[test]
fn the_variable_font_has_its_two_axes_and_a_static_font_has_none() {
    let font = variable(&[]).unwrap();
    let axes = font.axes();
    let tags: Vec<[u8; 4]> = axes.iter().map(|a| a.tag).collect();
    assert!(tags.contains(b"wght") && tags.contains(b"ROND"), "{axes:?}");
    let w = axes.iter().find(|a| &a.tag == b"wght").unwrap();
    assert!(w.min <= 100.0 && w.max >= 900.0 && (w.min..=w.max).contains(&w.default), "{w:?}");
    assert!(font.variations().is_empty());
    assert!(Font::from_bytes(asset("static/Doto-Black.ttf")).unwrap().axes().is_empty());
}

#[test]
fn the_variable_font_at_a_static_instances_location_draws_and_advances_as_that_instance() {
    for (variations, file) in [(vec![wght(900.0), rond(0.0)], "static/Doto-Black.ttf"), (vec![wght(900.0), rond(100.0)], "static/Doto_Rounded-Black.ttf"), (vec![wght(100.0), rond(0.0)], "static/Doto-Thin.ttf")] {
        let varied = variable(&variations).unwrap();
        let fixed = Font::from_bytes(asset(file)).unwrap();
        assert_eq!(varied.variations(), &variations[..]);
        for c in ['H', 'O', 'S', '8', 'a', 'g'] {
            let (bv, bf) = (bounds(&varied, c), bounds(&fixed, c));
            for k in 0..4 {
                assert!((bv[k] - bf[k]).abs() <= 1.0, "{file} {c}: outline box {bv:?} against {bf:?}");
            }
            let (iv, iff) = (ink(&varied, c) as f64, ink(&fixed, c) as f64);
            assert!((iv - iff).abs() <= iff * 0.01 + 255.0, "{file} {c}: coverage {iv} against {iff}");
            let (gv, gf) = (varied.glyph_for_char(c).unwrap(), fixed.glyph_for_char(c).unwrap());
            assert_eq!(varied.glyph_advance(gv, 20.0), fixed.glyph_advance(gf, 20.0), "{file} {c}: advance");
        }
        // Shaping and layout use the instance's advances.
        let text = "HELLO WORLD";
        let (sv, sf) = (shape_text(&varied, text, 30.0, &ShapingOptions::default()), shape_text(&fixed, text, 30.0, &ShapingOptions::default()));
        assert!((sv.width - sf.width).abs() < 0.01, "{file}: {} against {}", sv.width, sf.width);
        let pv = layout_paragraph(&varied, text, 30.0, &ParagraphOptions::default());
        let pf = layout_paragraph(&fixed, text, 30.0, &ParagraphOptions::default());
        assert!((pv.content_width - pf.content_width).abs() < 0.01);
    }
}

#[test]
fn a_heavier_location_draws_more_ink_than_a_lighter_one() {
    let (thin, black) = (variable(&[wght(100.0)]).unwrap(), variable(&[wght(900.0)]).unwrap());
    let regular = variable(&[wght(400.0)]).unwrap();
    assert!(ink(&black, 'O') > ink(&regular, 'O') && ink(&regular, 'O') > ink(&thin, 'O'), "{} {} {}", ink(&thin, 'O'), ink(&regular, 'O'), ink(&black, 'O'));
    // The default instance is the axis's default location.
    let default = variable(&[]).unwrap();
    let w = default.axes().into_iter().find(|a| &a.tag == b"wght").unwrap().default;
    assert_eq!(ink(&default, 'O'), ink(&variable(&[wght(w)]).unwrap(), 'O'));
    // A rendered paragraph (what text panels and the library's own text show) too.
    let total = |f: &Font| -> u64 {
        let p = layout_paragraph(f, "LOADING...", 48.0, &ParagraphOptions::default());
        render_paragraph(f, &p, &TextImageOptions::default()).pixels.chunks(4).map(|px| u64::from(px[3])).sum()
    };
    assert!(total(&black) > total(&thin) * 2, "{} against {}", total(&black), total(&thin));
}

#[test]
fn variations_that_cannot_be_honoured_are_refused_with_what_to_pass() {
    let unknown = variable(&[FontVariation::new(*b"wdth", 100.0)]).unwrap_err();
    assert!(unknown.contains("no variation axis \"wdth\"") && unknown.contains("wght") && unknown.contains("ROND"), "{unknown}");
    let range = variable(&[wght(1000.0)]).unwrap_err();
    assert!(range.contains("outside its range"), "{range}");
    let nan = variable(&[wght(f32::NAN)]).unwrap_err();
    assert!(nan.contains("outside its range"), "{nan}");
    let twice = variable(&[wght(500.0), wght(600.0)]).unwrap_err();
    assert!(twice.contains("given twice"), "{twice}");
    let fixed = Font::from_collection_with_variations(asset("static/Doto-Black.ttf"), 0, &[wght(900.0)]).unwrap_err();
    assert!(fixed.contains("not a variable font"), "{fixed}");
}
