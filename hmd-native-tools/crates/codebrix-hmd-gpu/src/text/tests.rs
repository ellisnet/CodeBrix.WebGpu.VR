//! Host tests of the text facility with a real font: Doto (SIL Open Font License 1.1), the font
//! the VR sample uses, read from the repository's test assets (`tests/assets/fonts/Doto/` at the
//! repository root, with its OFL.txt beside it; test assets only, never inside a package or a
//! crate).
//!
//! THE EXPECTED NUMBERS are not taken from this code. They were read from the font file's own
//! tables with a small independent reader (Python's `struct`, no font library) and are written
//! here as constants: Doto Regular has 1000 units per em; hhea and OS/2 typographic lines of
//! ascender 950, descender -250, gap 0, with USE_TYPO_METRICS set; cap height 700; x height 500;
//! 320 glyphs; every character glyph advances 600 units (a monospaced font) and `.notdef` 500;
//! there is no `kern`, GSUB or GPOS table, so shaping adds no kerning and joins nothing. The
//! character map gives H 36, e 151, l 195, o 210, S 71, C 13, O 57, R 68, E 21, space 256,
//! 0 319, I 38; `.notdef` has ink (2 contours, box 50,-300 .. 450,900), I has 11 contours (dots,
//! box 124,24 .. 376,676), O 16 (box 24,24 .. 476,676), the space none.
//!
//! At an em size of 20 pixels one unit is 0.02 px: a character is 12 px wide, `.notdef` 10 px,
//! the ascent 19 px, the descent 5 px, a line 24 px.

use std::path::PathBuf;

use crate::text::{
    fit_paragraph, glyph_outline, layout_paragraph, measure_text, rasterize_glyph, render_paragraph, shape_text, Font, GlyphAtlas, GlyphAtlasOptions, LineEnd, MissingCharacter, OutlineCommand, Paragraph, ParagraphOptions, ShapingOptions, TextAlign, TextImageOptions,
};

/// The Doto Regular file of the repository's test assets.
fn doto_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts/Doto/static/Doto-Regular.ttf")
}

fn doto() -> Font {
    let path = doto_path();
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("the test font {} cannot be read: {e}", path.display()));
    Font::from_bytes(bytes).unwrap()
}

fn plain() -> ShapingOptions {
    ShapingOptions::default()
}

/// The width of `n` characters at 20 px (12 px each).
fn chars(n: usize) -> f32 {
    n as f32 * 12.0
}

fn in_box(width: f32) -> ParagraphOptions {
    ParagraphOptions { width, ..ParagraphOptions::default() }
}

fn line_texts<'a>(paragraph: &Paragraph, text: &'a str) -> Vec<&'a str> {
    paragraph.lines.iter().map(|l| &text[l.text_start..l.text_end]).collect()
}

const FOX: &str = "the quick brown fox jumps over the lazy dog";

#[test]
fn bytes_that_are_not_a_font_are_refused_with_what_to_pass() {
    let empty = Font::from_bytes(Vec::new()).unwrap_err();
    let junk = Font::from_bytes(b"not a font at all".to_vec()).unwrap_err();
    assert!(empty.contains("it is empty") && empty.contains("TrueType or OpenType"), "{empty}");
    assert!(junk.contains("could not be read as a font"), "{junk}");
}

#[test]
fn the_font_has_the_metrics_its_tables_hold() {
    let font = doto();
    let em = font.metrics(1000.0);
    assert_eq!(font.family_name(), "Doto");
    assert_eq!(font.units_per_em(), 1000.0);
    assert_eq!(font.glyph_count(), 320);
    assert_eq!((em.ascent, em.descent, em.line_gap, em.line_height), (950.0, 250.0, 0.0, 1200.0));
    assert_eq!((em.cap_height, em.x_height), (700.0, 500.0));
    let small = font.metrics(20.0);
    assert!((small.ascent - 19.0).abs() < 1e-5 && (small.descent - 5.0).abs() < 1e-5 && (small.line_height - 24.0).abs() < 1e-5, "{small:?}");
    assert_eq!(font.metrics(-1.0).line_height, 0.0);
}

#[test]
fn a_font_is_a_shared_handle_usable_from_any_thread() {
    fn send_and_sync<T: Send + Sync>() {}
    send_and_sync::<Font>();
    let font = doto();
    let clone = font.clone();
    assert_eq!(clone, font);
    assert_ne!(Font::from_bytes(std::fs::read(doto_path()).unwrap()).unwrap(), font, "a font read again is another font");
    let width = std::thread::spawn(move || shape_text(&clone, "Hello", 20.0, &ShapingOptions::default()).width).join().unwrap();
    assert_eq!(width, chars(5));
}

#[test]
fn the_character_map_gives_the_glyphs_of_the_tables_and_reports_what_is_missing() {
    let font = doto();
    let ids: Vec<Option<u32>> = "HeloSCORE 0I".chars().map(|c| font.glyph_for_char(c)).collect();
    assert_eq!(ids, [36, 151, 195, 210, 71, 13, 57, 68, 21, 256, 319, 38].map(Some).to_vec());
    assert_eq!(font.glyph_for_char('日'), None);
    assert_eq!(font.missing_characters("A日B שׁ"), vec![
        MissingCharacter { text_index: 1, character: '日' },
        MissingCharacter { text_index: 6, character: 'ש' },
        MissingCharacter { text_index: 8, character: '\u{05C1}' },
    ]);
    assert!(font.missing_characters("Hello, world\n").is_empty(), "a line break is not missing");
    assert!(font.missing_characters("of\u{200C}fice").is_empty(), "a zero-width non-joiner is invisible, never missing");
}

#[test]
fn shaping_advances_every_character_by_its_own_advance() {
    let font = doto();
    // At 1000 px one pixel is one font unit.
    assert_eq!(shape_text(&font, "SCORE 0", 1000.0, &plain()).width, 4200.0);
    let hello = shape_text(&font, "Hello", 20.0, &plain());
    assert_eq!(hello.width, chars(5));
    assert_eq!(hello.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>(), vec![36, 151, 195, 195, 210]);
    for (i, g) in hello.glyphs.iter().enumerate() {
        assert!((g.x - chars(i)).abs() < 1e-4 && (g.advance - 12.0).abs() < 1e-5, "{g:?}");
    }
    // No kern table: switching kerning off changes nothing.
    assert_eq!(shape_text(&font, "AV", 20.0, &ShapingOptions { kerning: false, ..plain() }).width, chars(2));
    assert_eq!(shape_text(&font, "AV", 20.0, &plain()).width, chars(2));
}

#[test]
fn offsets_are_utf8_bytes_and_letter_spacing_goes_after_every_cluster() {
    let font = doto();
    let accented = shape_text(&font, "éa", 20.0, &plain());
    assert_eq!(accented.glyphs.iter().map(|g| (g.glyph_id, g.text_index)).collect::<Vec<_>>(), vec![(152, 0), (font.glyph_for_char('a').unwrap(), 2)], "é is one precomposed glyph of two bytes");
    let tight = shape_text(&font, "office", 20.0, &plain());
    let wide = shape_text(&font, "office", 20.0, &ShapingOptions { letter_spacing: 2.0, ..plain() });
    assert_eq!(tight.glyphs.len(), 6, "no ligature table: six clusters");
    assert!((wide.width - tight.width - 12.0).abs() < 1e-4, "{} -> {}", tight.width, wide.width);
}

#[test]
fn a_missing_character_is_notdef_with_its_own_advance_and_is_reported() {
    let font = doto();
    let shaped = shape_text(&font, "A日B", 20.0, &plain());
    assert_eq!(shaped.missing, vec![MissingCharacter { text_index: 1, character: '日' }]);
    assert_eq!(shaped.glyphs.len(), 3);
    assert!(shaped.glyphs[1].is_missing && shaped.glyphs[1].glyph_id == 0);
    assert!((shaped.glyphs[1].advance - 10.0).abs() < 1e-5, ".notdef advances 500 units");
    assert!((shaped.width - 34.0).abs() < 1e-4);
    let notdef = glyph_outline(&font, 0).bounds.unwrap();
    assert_eq!((notdef.min_x, notdef.min_y, notdef.max_x, notdef.max_y), (50.0, -300.0, 450.0, 900.0));
}

#[test]
fn a_right_to_left_line_is_shaped_in_drawing_order() {
    let font = doto();
    let shaped = shape_text(&font, "שלום", 20.0, &plain());
    assert!(shaped.right_to_left);
    assert_eq!(shaped.missing.len(), 4);
    assert_eq!(shaped.glyphs[0].text_index, 6, "drawing order is visual: the last character comes first");
    assert!(!shape_text(&font, "abc", 20.0, &plain()).right_to_left);
}

#[test]
fn nothing_is_shaped_for_empty_text_or_a_size_that_cannot_be_drawn() {
    let font = doto();
    assert!(shape_text(&font, "", 20.0, &plain()).glyphs.is_empty());
    for size in [0.0, -2.0, f32::NAN] {
        let shaped = shape_text(&font, "abc", size, &plain());
        assert!(shaped.glyphs.is_empty() && shaped.width == 0.0 && shaped.size == 0.0, "{size}");
    }
}

#[test]
fn measuring_gives_each_lines_width_and_the_vertical_metrics() {
    let font = doto();
    let one = measure_text(&font, "SCORE 0", 1000.0, &plain());
    let two = measure_text(&font, "SCORE 0\r\nHi", 1000.0, &plain());
    let empty = measure_text(&font, "", 1000.0, &plain());
    assert_eq!((one.width, one.line_count, one.height), (4200.0, 1, 1200.0));
    assert_eq!(two.line_widths, vec![4200.0, 1200.0], "a \\r before the line break is dropped");
    assert_eq!((two.width, two.line_count), (4200.0, 2));
    assert_eq!(two.height, 950.0 + 250.0 + 1200.0);
    assert_eq!((empty.width, empty.line_count, empty.height), (0.0, 1, 1200.0));
}

#[test]
fn outlines_are_font_units_with_y_up() {
    let font = doto();
    let i = glyph_outline(&font, 38);
    let o = glyph_outline(&font, 57);
    let space = glyph_outline(&font, 256);
    let contours = |c: &[OutlineCommand]| c.iter().filter(|c| matches!(c, OutlineCommand::MoveTo { .. })).count();
    assert_eq!((contours(&i.commands), contours(&o.commands)), (11, 16), "one contour per dot");
    let b = o.bounds.unwrap();
    assert_eq!((b.min_x, b.min_y, b.max_x, b.max_y), (24.0, 24.0, 476.0, 676.0));
    assert!(space.commands.is_empty() && space.bounds.is_none());
    assert!(glyph_outline(&font, font.glyph_count() + 10).commands.is_empty());
}

#[test]
fn a_real_glyph_is_rasterised_above_the_baseline_with_a_clear_margin() {
    let font = doto();
    // "I" at 100 px: ink from 2.4 px to 67.6 px above the baseline, 12.4 .. 37.6 px right of the
    // pen; the bitmap keeps one empty pixel on every side.
    let i = rasterize_glyph(&font, 38, 100.0, 0.0);
    assert_eq!(i.top, -69, "{i:?}: the ink's top (67.6 px) rounded out, plus the margin");
    assert_eq!(i.top + i.height as i32, -1, "{i:?}: the ink ends 2.4 px above the baseline; the margin row");
    assert_eq!(i.left, 11, "{i:?}");
    assert_eq!(i.left + i.width as i32, 39, "{i:?}");
    let first_row = &i.coverage[..i.width as usize];
    assert!(first_row.iter().all(|c| *c == 0), "the margin");
    assert!(i.coverage.iter().filter(|c| **c == 255).count() > 100, "the dots are filled");
    assert!(rasterize_glyph(&font, 256, 64.0, 0.0).is_empty());
}

#[test]
fn a_paragraph_wraps_after_spaces_at_the_last_word_that_fits() {
    let font = doto();
    // Room for "the quick brown" (15 characters, 180 px) and a little, not for "... fox".
    let paragraph = layout_paragraph(&font, FOX, 20.0, &in_box(183.0));
    let lines = line_texts(&paragraph, FOX);
    assert_eq!(lines, vec!["the quick brown", "fox jumps over", "the lazy dog"]);
    assert_eq!(paragraph.lines.iter().map(|l| l.width).collect::<Vec<_>>(), vec![chars(15), chars(14), chars(12)]);
    assert!(paragraph.lines[..2].iter().all(|l| l.end == LineEnd::Wrapped));
    assert_eq!(paragraph.lines[2].end, LineEnd::TextEnd);
    assert!(paragraph.fits() && !paragraph.truncated && paragraph.text_end == FOX.len());
    assert_eq!(paragraph.lines.iter().map(|l| l.baseline).collect::<Vec<_>>(), vec![0.0, 24.0, 48.0]);
    assert!((paragraph.height - (19.0 + 5.0 + 2.0 * 24.0)).abs() < 1e-4);
    assert_eq!(paragraph.content_width, chars(15));
    let fox = &paragraph.line_glyphs(1)[0];
    assert_eq!((fox.x, fox.y, fox.line), (0.0, 24.0, 1));
}

#[test]
fn a_word_wider_than_the_box_is_broken_inside_itself_as_a_last_resort() {
    let font = doto();
    let text = "a Supercalifragilistic word";
    let paragraph = layout_paragraph(&font, text, 20.0, &in_box(chars(8) + 0.5));
    let lines = line_texts(&paragraph, text);
    assert_eq!(lines, vec!["a", "Supercal", "ifragili", "stic", "word"]);
    assert_eq!(paragraph.lines[1].end, LineEnd::WordBroken);
    let rebuilt: String = paragraph.lines.iter().map(|l| &text[l.text_start..l.next_start]).collect();
    assert_eq!(rebuilt, text);
    assert!(!paragraph.fits(), "a broken word is not a fit");
}

#[test]
fn spaces_at_a_break_count_neither_towards_the_width_nor_the_next_line() {
    let font = doto();
    let text = "aaa    aaa";
    let paragraph = layout_paragraph(&font, text, 20.0, &in_box(chars(3) + 1.0));
    let unwrapped = layout_paragraph(&font, "abc   ", 20.0, &ParagraphOptions::default());
    assert_eq!(line_texts(&paragraph, text), vec!["aaa", "aaa"]);
    assert_eq!(paragraph.lines[0].width, chars(3));
    assert_eq!((paragraph.lines[0].text_end, paragraph.lines[0].next_start, paragraph.lines[1].text_start), (3, 7, 7));
    assert_eq!(unwrapped.lines[0].width, chars(3), "spaces at a line's end never count");
}

#[test]
fn a_line_break_in_the_text_still_breaks_and_crlf_is_one_break() {
    let font = doto();
    let text = "one\r\ntwo\n\nthree";
    let paragraph = layout_paragraph(&font, text, 20.0, &in_box(1000.0));
    assert_eq!(line_texts(&paragraph, text), vec!["one", "two", "", "three"]);
    let ends: Vec<LineEnd> = paragraph.lines.iter().map(|l| l.end).collect();
    assert_eq!(ends, vec![LineEnd::LineBreak, LineEnd::LineBreak, LineEnd::LineBreak, LineEnd::TextEnd]);
    assert_eq!(paragraph.lines[0].next_start, 5);
    assert!((paragraph.height - (19.0 + 5.0 + 3.0 * 24.0)).abs() < 1e-4);
}

#[test]
fn each_alignment_moves_each_line_by_the_space_left_over_or_half_of_it() {
    let font = doto();
    let text = "abc\nlonger line";
    let options = |align| ParagraphOptions { width: 300.0, align, ..ParagraphOptions::default() };
    let left = layout_paragraph(&font, text, 20.0, &options(TextAlign::Left));
    let right = layout_paragraph(&font, text, 20.0, &options(TextAlign::Right));
    let center = layout_paragraph(&font, text, 20.0, &options(TextAlign::Center));
    assert_eq!(left.lines.iter().map(|l| l.x).collect::<Vec<_>>(), vec![0.0, 0.0]);
    assert_eq!(right.lines.iter().map(|l| l.x).collect::<Vec<_>>(), vec![300.0 - 36.0, 300.0 - 132.0]);
    assert_eq!(center.lines.iter().map(|l| l.x).collect::<Vec<_>>(), vec![132.0, 84.0]);
    for index in 0..2 {
        for ((l, r), c) in left.line_glyphs(index).iter().zip(right.line_glyphs(index)).zip(center.line_glyphs(index)) {
            assert_eq!(r.x - l.x, right.lines[index].x);
            assert_eq!(c.x - l.x, center.lines[index].x);
        }
    }
    let unboxed = layout_paragraph(&font, "a\nwide line", 20.0, &ParagraphOptions { align: TextAlign::Right, ..ParagraphOptions::default() });
    assert_eq!(unboxed.box_width, f32::INFINITY);
    assert_eq!((unboxed.lines[0].x, unboxed.lines[1].x), (chars(8), 0.0), "without a width, aligned within the widest line");
}

#[test]
fn break_anywhere_breaks_between_any_two_characters() {
    let font = doto();
    let text = "abcdefghij";
    let anywhere = layout_paragraph(&font, text, 20.0, &ParagraphOptions { width: chars(4) + 0.5, break_anywhere: true, ..ParagraphOptions::default() });
    assert_eq!(line_texts(&anywhere, text), vec!["abcd", "efgh", "ij"]);
    assert!(anywhere.lines[..2].iter().all(|l| l.end == LineEnd::Wrapped));
    assert!(anywhere.fits());
}

#[test]
fn a_line_limit_or_a_height_limit_cuts_the_rest_and_says_where() {
    let font = doto();
    let options = |max_lines, max_height| ParagraphOptions { width: 183.0, max_lines, max_height, ..ParagraphOptions::default() };
    let two = layout_paragraph(&font, FOX, 20.0, &options(Some(2), None));
    let by_height = layout_paragraph(&font, FOX, 20.0, &options(None, Some(19.0 + 5.0 + 24.0 + 0.5)));
    let none = layout_paragraph(&font, FOX, 20.0, &options(None, Some(19.0)));
    assert_eq!(two.lines.len(), 2);
    assert!(two.truncated && !two.fits());
    assert_eq!(two.text_end, "the quick brown fox jumps over".len());
    assert_eq!(by_height.lines, two.lines);
    assert!(none.lines.is_empty() && none.truncated && none.height == 0.0 && none.text_end == 0);
}

#[test]
fn shrink_to_fit_finds_the_largest_size_that_fits_between_the_bounds() {
    let font = doto();
    // One line of "SCORE 0" (7 characters, 4.2 em) in 210 px: 50 px exactly.
    let fit = fit_paragraph(&font, "SCORE 0", 4.0, 80.0, &ParagraphOptions { width: 210.0, max_lines: Some(1), ..ParagraphOptions::default() });
    assert!(fit.fits);
    assert_eq!(fit.size, 50.0);
    let roomy = fit_paragraph(&font, "hi", 4.0, 30.0, &ParagraphOptions { width: 210.0, ..ParagraphOptions::default() });
    assert!(roomy.fits && roomy.size == 30.0, "the maximum when it fits");
}

#[test]
fn an_empty_text_is_one_empty_line_and_a_bad_size_is_an_empty_paragraph() {
    let font = doto();
    let empty = layout_paragraph(&font, "", 20.0, &in_box(100.0));
    let bad = layout_paragraph(&font, "text", f32::NAN, &in_box(100.0));
    assert_eq!(empty.lines.len(), 1);
    assert!(empty.glyphs.is_empty() && empty.lines[0].width == 0.0 && empty.fits());
    assert!(bad.lines.is_empty() && bad.size == 0.0);
}

#[test]
fn the_atlas_puts_quads_on_whole_pixels_and_keeps_each_glyph_once_per_size() {
    let font = doto();
    let mut atlas = GlyphAtlas::new(GlyphAtlasOptions::default());
    atlas.take_dirty();
    let first = atlas.layout_text(&font, "SCORE 0", 24.0, &plain()).unwrap();
    let glyphs = atlas.glyph_count();
    let revision = atlas.revision();
    let again = atlas.layout_text(&font, "SCORE 0", 24.0, &plain()).unwrap();
    assert_eq!(first.quads.len(), 6, "every glyph with ink: the space has none");
    assert_eq!(glyphs, 7, "S C O R E 0 and the space, each once");
    assert!(atlas.take_dirty().is_some());
    assert_eq!(again, first);
    assert_eq!(atlas.revision(), revision, "the second layout added nothing");
    assert!((first.metrics.width - 7.0 * 14.4).abs() < 1e-4, "{}", first.metrics.width);
    for q in &first.quads {
        assert_eq!((q.x.fract(), q.y.fract()), (0.0, 0.0), "{q:?}");
        assert!(q.y < 0.0, "ink above the baseline: {q:?}");
    }
}

#[test]
fn a_paragraph_is_drawn_into_a_picture_where_the_layout_put_it() {
    let font = doto();
    let paragraph = layout_paragraph(&font, "I", 100.0, &ParagraphOptions::default());
    let image = render_paragraph(&font, &paragraph, &TextImageOptions { color: [255, 200, 0, 255], background: [0, 0, 64, 255], padding: 4, ..TextImageOptions::default() });
    // 60 px wide plus padding; 95 + 25 px tall plus padding; the origin 4 px in, 95 px down.
    assert_eq!((image.width, image.height), (68, 128));
    assert_eq!(image.origin, (4.0, 99.0));
    // The dots of the I: within x 4 + 12.4 .. 4 + 37.6 and y 99 - 67.6 .. 99 - 2.4, some pixel is
    // the full text colour; outside that box every pixel is the background.
    let mut ink = 0;
    for y in 0..image.height {
        for x in 0..image.width {
            let p = image.pixel(x, y).unwrap();
            let inside = (16..=42).contains(&x) && (31..=97).contains(&y);
            if p == [255, 200, 0, 255] {
                ink += 1;
                assert!(inside, "ink at ({x}, {y})");
            }
            if !inside {
                assert_eq!(p, [0, 0, 64, 255], "background at ({x}, {y})");
            }
        }
    }
    // Eleven dots of about 3.6 px radius at this size: well over a hundred fully covered pixels.
    assert!(ink > 150, "{ink}");
}
