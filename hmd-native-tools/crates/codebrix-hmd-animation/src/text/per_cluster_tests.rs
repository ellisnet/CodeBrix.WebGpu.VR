//! Host tests of per-cluster shaping against the source library: the expected values were dumped
//! by CodeBrix.Imaging.Drawing (the C# library the contract mirrors) laying out and measuring the
//! same texts with `TextShapingMode.PerCluster`, in the same fonts (Roboto Regular, Open Sans
//! Regular, Doto Regular from tests/assets/fonts). A test that finds no font says so and passes
//! without checking (the fonts are test assets, never in the crate).

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::shapes::{TextShape, TextShapeOptions};
use crate::text::{FontRegistry, MeasureTextOptions, MissingCharacterMode, TextAlign, TextLayoutEngine, TextLayoutOptions, TextLayoutResult, TextRunDescriptor, TextShapingMode, TextTrimming, TextVerticalAlign};

fn font_bytes(folder: &str, file: &str) -> Option<Vec<u8>> {
    let root = match std::env::var("CODEBRIX_HMD_ANIMATION_TEST_FONTS") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts"),
    };
    match std::fs::read(root.join(folder).join(file)) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            eprintln!("per-cluster tests: {folder}/{file} not found - skipped");
            None
        }
    }
}

/// Roboto, Open Sans and Doto, registered in that order (the dump's registry).
fn fonts() -> Option<FontRegistry> {
    let fonts = FontRegistry::new();
    fonts.register_font(font_bytes("Roboto", "Roboto-Regular.ttf")?, None).unwrap();
    fonts.register_font(font_bytes("OpenSans", "OpenSans-Regular.ttf")?, None).unwrap();
    fonts.register_font(font_bytes("Doto/static", "Doto-Regular.ttf")?, None).unwrap();
    Some(fonts)
}

const HEBREW: &str = "\u{05E9}\u{05DC}\u{05D5}\u{05DD}";

/// The layout cases of the dump: name, family, size, text, options, run tracking.
fn layout_cases() -> Vec<(&'static str, &'static str, f32, String, TextLayoutOptions, f32)> {
    let soft = "Silben\u{00AD}trennung super\u{00AD}cali\u{00AD}fragilistic\u{00AD}expialidocious and more".to_string();
    vec![
        ("latin", "Roboto", 40.0, "office affluent AVATAR Type, x\u{0301} and e\u{0301}t\u{00E9}".to_string(), TextLayoutOptions::default(), 0.0),
        ("wrapped", "Open Sans", 40.0, format!("office affluent AVATAR Type, x\u{0301} and e\u{0301}t\u{00E9} {HEBREW}"), TextLayoutOptions { max_width: Some(300.0), ..TextLayoutOptions::default() }, 0.0),
        ("tall", "Roboto", 2048.0, "A\u{00C5}".to_string(), TextLayoutOptions::default(), 0.0),
        ("tabs", "Roboto", 24.0, "a\tb c\t\td\nNumber\t12\tend".to_string(), TextLayoutOptions { max_width: Some(600.0), align: TextAlign::Center, ..TextLayoutOptions::default() }, 0.0),
        ("soft", "Roboto", 30.0, soft, TextLayoutOptions { max_width: Some(260.0), ..TextLayoutOptions::default() }, 0.0),
        ("tofu", "Open Sans", 100.0, "A\u{65E5}B \u{05D0}".to_string(), TextLayoutOptions::default(), 0.0),
        ("hebrew", "Open Sans", 40.0, format!("{HEBREW} \u{05E2}\u{05D5}\u{05DC}\u{05DD}"), TextLayoutOptions::default(), 0.0),
        ("mixed", "Open Sans", 40.0, format!("ab {HEBREW} cd"), TextLayoutOptions::default(), 0.0),
        ("doto", "Doto", 48.0, "Doto WAVE 0123 office \u{00C5}x\u{0301}".to_string(), TextLayoutOptions::default(), 0.0),
        (
            "justify",
            "Roboto",
            36.0,
            "The quick brown fox jumps over the lazy dog, AVATAR Type office affluent waffle.".to_string(),
            TextLayoutOptions { max_width: Some(400.0), align: TextAlign::Justify, max_lines: 2, trimming: TextTrimming::WordEllipsis, ..TextLayoutOptions::default() },
            0.05,
        ),
        ("ligatures", "Open Sans", 32.0, "fi fl ffi \u{00C5}ngstr\u{00F6}m \u{00C9} To Wa".to_string(), TextLayoutOptions { kerning: false, ..TextLayoutOptions::default() }, 0.0),
        ("marks", "Roboto", 40.0, "x\u{0301}\u{0323}y a\u{0300}\u{0301}b".to_string(), TextLayoutOptions::default(), 0.0),
        ("ignorable", "Roboto", 40.0, "a\u{200B}b\u{200D}c\u{00AD}d".to_string(), TextLayoutOptions::default(), 0.0),
        (
            "vcenter",
            "Open Sans",
            28.0,
            "Line one\nLine \u{00C5} two\n\nend".to_string(),
            TextLayoutOptions { max_height: Some(300.0), vertical_align: TextVerticalAlign::Center, line_spacing: 1.25, ..TextLayoutOptions::default() },
            0.0,
        ),
    ]
}

/// The single-line cases of the dump: name, family, size, text, tracking, missing-character mode.
fn shape_cases() -> Vec<(&'static str, &'static str, f32, String, f32, MissingCharacterMode)> {
    let fd = MissingCharacterMode::FontDefault;
    vec![
        ("s-latin", "Roboto", 40.0, "office AVATAR Type, x\u{0301} e\u{0301}t\u{00E9}".to_string(), 0.0, fd),
        ("s-latin-tracked", "Roboto", 40.0, "office AVATAR Type, x\u{0301} e\u{0301}t\u{00E9}".to_string(), 0.1, fd),
        ("s-tall", "Roboto", 2048.0, "A\u{00C5}".to_string(), 0.0, fd),
        ("s-tall-tracked", "Roboto", 2048.0, "A\u{00C5}".to_string(), 0.05, fd),
        ("s-hebrew", "Open Sans", 40.0, format!("{HEBREW} ab"), 0.0, fd),
        ("s-hebrew-tracked", "Open Sans", 40.0, format!("{HEBREW} ab"), 0.1, fd),
        ("s-tofu", "Open Sans", 100.0, "A\u{65E5}B".to_string(), 0.0, MissingCharacterMode::ShowTofu),
        ("s-doto", "Doto", 64.0, "Doto WAVE \u{00C5}".to_string(), 0.0, fd),
        ("s-doto-tracked", "Doto", 64.0, "Doto WAVE \u{00C5}".to_string(), 0.2, fd),
        ("s-tabs", "Open Sans", 24.0, "a\tb c".to_string(), 0.0, fd),
        ("s-soft", "Roboto", 30.0, "Silben\u{00AD}trennung".to_string(), 0.0, fd),
        ("s-mark-open", "Open Sans", 50.0, "e\u{0301}x\u{0301} \u{00C5}".to_string(), 0.0, fd),
        ("s-mark-open-tracked", "Open Sans", 50.0, "e\u{0301}x\u{0301} \u{00C5}".to_string(), 0.02, fd),
        ("s-tofu-tracked", "Roboto", 60.0, "A\u{65E5}B\u{05D0}".to_string(), 0.1, MissingCharacterMode::ShowTofu),
        ("s-blank", "Open Sans", 60.0, "A\u{65E5}B".to_string(), 0.0, MissingCharacterMode::Blank),
        ("s-shy-alone", "Roboto", 30.0, "\u{00AD}".to_string(), 0.0, fd),
        ("s-ignorables", "Roboto", 40.0, "a\u{200B}b\u{200D}c\u{2060}d\u{FEFF}e\u{200E}f".to_string(), 0.0, fd),
        ("s-ignorables-open", "Open Sans", 40.0, "a\u{200B}b\u{200D}c\u{2060}d\u{FEFF}e\u{200E}f\u{00AD}g".to_string(), 0.0, fd),
        ("s-shy-tracked", "Roboto", 30.0, "a\u{00AD}b".to_string(), 0.1, fd),
        ("s-inv-200B", "Open Sans", 40.0, "a\u{200B}b".to_string(), 0.0, fd),
        ("s-inv-200C", "Open Sans", 40.0, "a\u{200C}b".to_string(), 0.0, fd),
        ("s-inv-200D", "Open Sans", 40.0, "a\u{200D}b".to_string(), 0.0, fd),
        ("s-inv-2060", "Open Sans", 40.0, "a\u{2060}b".to_string(), 0.0, fd),
        ("s-inv-FEFF", "Open Sans", 40.0, "a\u{FEFF}b".to_string(), 0.0, fd),
        ("s-inv-200E", "Open Sans", 40.0, "a\u{200E}b".to_string(), 0.0, fd),
        ("s-inv-00AD", "Open Sans", 40.0, "a\u{00AD}b".to_string(), 0.0, fd),
        ("s-inv-034F", "Open Sans", 40.0, "a\u{034F}b".to_string(), 0.0, fd),
    ]
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if (c as u32) < 0x20 || (c as u32) > 0x7E || c == '"' || c == '\\' {
            let _ = write!(out, "\\u{{{:04X}}}", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

/// The dump in the C# probe's format, for the cases above.
fn dump(fonts: &FontRegistry, shaping: TextShapingMode) -> String {
    let mut out = String::new();
    for (name, family, size, text, options, tracking) in layout_cases() {
        let mut run = TextRunDescriptor::new(&text, size, Some(family)).unwrap();
        run = run.with_tracking(tracking).unwrap();
        let options = TextLayoutOptions { missing_characters: MissingCharacterMode::FontDefault, ..options };
        let options = if name == "tofu" { TextLayoutOptions { missing_characters: MissingCharacterMode::ShowTofu, ..options } } else { options };
        let r = TextLayoutEngine::layout_runs_with_shaping(fonts, &[run], Some(&options), shaping).unwrap();
        write_layout(&mut out, name, &text, &r);
    }
    {
        let runs = [
            TextRunDescriptor::new("Big \u{00C5} ", 60.0, Some("Roboto")).unwrap(),
            TextRunDescriptor::new("small words e\u{0301} ", 20.0, Some("Open Sans")).unwrap().with_tracking(0.1).unwrap(),
            TextRunDescriptor::new("A\u{00C5} x\u{0301} office", 40.0, Some("Roboto")).unwrap(),
        ];
        let options = TextLayoutOptions { max_width: Some(300.0), align: TextAlign::Right, missing_characters: MissingCharacterMode::FontDefault, ..TextLayoutOptions::default() };
        let r = TextLayoutEngine::layout_runs_with_shaping(fonts, &runs, Some(&options), shaping).unwrap();
        write_layout(&mut out, "runs", r.text(), &r);
    }
    for (name, family, size, text, tracking, missing) in shape_cases() {
        let options = TextShapeOptions { family_name: Some(family.to_string()), tracking, missing_characters: missing, ..TextShapeOptions::default() };
        let shape = TextShape::new_with_shaping(&text, 0.0, 0.0, size, fonts, options, shaping).unwrap();
        let b = shape.get_bounds();
        let measured = fonts.measure_text_with_shaping(&text, size, &MeasureTextOptions { tracking, family_name: Some(family.to_string()), kerning: true }, shaping).unwrap();
        let _ = writeln!(out, "S {name} \"{}\" width {} measure {} bounds {} {} {} {} contours {}", escape(&text), shape.width(), measured, b.x, b.y, b.x + b.width, b.y + b.height, shape.get_outline().contour_count());
    }
    out
}

fn write_layout(out: &mut String, name: &str, text: &str, r: &TextLayoutResult) {
    let _ = writeln!(out, "L {name} \"{}\" box {} {} lines {} clusters {}", escape(text), r.width(), r.height(), r.lines().len(), r.clusters().len());
    for l in r.lines() {
        let _ = writeln!(out, "  line {} {} top {} left {} width {} baseline {} first {} count {}", l.text_index, l.text_length, l.top, l.left, l.width, l.baseline(), l.first_cluster, l.cluster_count);
    }
    for c in r.clusters() {
        let ink = c.ink_bounds.map_or("none".to_string(), |i| format!("{} {} {} {}", i.x, i.y, i.x + i.width, i.y + i.height));
        let _ = writeln!(out, "  c {} {} \"{}\" x {} y {} adv {} ws {} ink {}", c.text_index, c.text_length, escape(&c.text), c.origin.x, c.origin.y, c.advance, u8::from(c.is_white_space), ink);
    }
}

/// Writes the dump to $CODEBRIX_HMD_PER_CLUSTER_DUMP (a folder) when it is set - the tool used to
/// compare every number with the source library's dump.
#[test]
fn per_cluster_dump_for_comparison() {
    let Ok(folder) = std::env::var("CODEBRIX_HMD_PER_CLUSTER_DUMP") else { return };
    let Some(fonts) = fonts() else { return };
    std::fs::write(PathBuf::from(&folder).join("native-per.txt"), dump(&fonts, TextShapingMode::PerCluster)).unwrap();
    std::fs::write(PathBuf::from(&folder).join("native-whole.txt"), dump(&fonts, TextShapingMode::WholeParagraph)).unwrap();
}

/// The numbers of a dump line, and its other words (quoted texts kept whole).
fn split_line(line: &str) -> (Vec<f32>, Vec<String>) {
    let mut numbers = Vec::new();
    let mut words = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        let (token, tail) = if let Some(quoted) = rest.strip_prefix('"') {
            let end = quoted.find('"').map_or(quoted.len(), |e| e + 1);
            (&rest[..end + 1], &rest[(end + 1).min(rest.len())..])
        } else {
            let end = rest.find(' ').unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        };
        match token.parse::<f32>() {
            Ok(v) if !token.starts_with('"') => numbers.push(v),
            _ => words.push(token.to_string()),
        }
        rest = tail.trim_start();
    }
    (numbers, words)
}

/// Compares the native dump with the source library's, case by case: every line, cluster text and
/// count the same, and every number within `tolerance` units. The Doto cases are compared in
/// their structure only: the source library reads Doto's short horizontal metrics table wrongly
/// (every glyph past the table's second entry gets its FIRST advance, 500 units instead of 600),
/// so its Doto numbers are not the font's.
fn compare_with_source(native: &str, expected: &str, tolerance: f32) -> f32 {
    let expected: Vec<&str> = expected.lines().filter(|l| !l.starts_with('#')).collect();
    let native: Vec<&str> = native.lines().collect();
    assert_eq!(native.len(), expected.len(), "the dumps have different lengths");
    let mut case = String::new();
    let mut largest = 0.0f32;
    for (n, e) in native.iter().zip(&expected) {
        if e.starts_with("L ") || e.starts_with("S ") {
            case = e.split(' ').nth(1).unwrap_or("").to_string();
        }
        let (nn, nw) = split_line(n);
        let (en, ew) = split_line(e);
        assert_eq!(nw, ew, "case {case}: native '{n}' vs source '{e}'");
        assert_eq!(nn.len(), en.len(), "case {case}: native '{n}' vs source '{e}'");
        if case.contains("doto") {
            continue;
        }
        for (a, b) in nn.iter().zip(&en) {
            let d = (a - b).abs();
            assert!(d <= tolerance, "case {case}: {a} vs {b} (by {d})\n  native '{n}'\n  source '{e}'");
            largest = largest.max(d);
        }
    }
    largest
}

#[test]
fn per_cluster_layout_and_lines_match_the_source_library() {
    let Some(fonts) = fonts() else { return };
    let largest = compare_with_source(&dump(&fonts, TextShapingMode::PerCluster), include_str!("per_cluster_expected.txt"), 1e-4);
    // Positions, advances, widths and ink agree to the last float bits but for rounding in the
    // order of additions (largest seen: 1.5e-5 units).
    assert!(largest < 1e-4);
}

#[test]
fn the_bidirectional_order_reverses_right_to_left_stretches_only() {
    use crate::text::per_cluster::{visual_runs, VisualRun};
    let run = |start, end, right_to_left| VisualRun { start, end, right_to_left };
    assert_eq!(visual_runs("abc def"), [run(0, 7, false)]);
    // Left-to-right paragraph: the Hebrew word (8 bytes) is one right-to-left run; the spaces
    // around it take the paragraph's direction.
    assert_eq!(visual_runs(&format!("ab {HEBREW} cd")), [run(0, 3, false), run(3, 11, true), run(11, 14, false)]);
    // Right-to-left paragraph: everything is reversed; the Latin word keeps its order inside.
    assert_eq!(visual_runs(&format!("{HEBREW} ab {HEBREW}")), [run(11, 20, true), run(9, 11, false), run(0, 9, true)]);
    // Numbers after Arabic letters are Arabic numbers (level 2): their run keeps left-to-right order.
    assert_eq!(visual_runs("\u{0627}12"), [run(2, 4, false), run(0, 2, true)]);
}

#[test]
fn a_mark_typed_alone_is_a_cluster_whose_width_pulls_the_text_left_and_a_tall_glyph_drops() {
    let Some(fonts) = fonts() else { return };
    let per = |text: &str, size: f32| TextLayoutEngine::layout_with_shaping(&fonts, text, size, Some("Roboto"), None, TextShapingMode::PerCluster).unwrap();
    // Roboto has no single x-acute glyph: the acute is a cluster of its own, its width its ink's
    // right edge (-241 units at 2048: -241 at size 2048).
    let marked = per("x\u{0301}y", 2048.0);
    assert_eq!(marked.clusters().len(), 3);
    assert!((marked.clusters()[1].advance + 241.0).abs() < 0.01);
    assert!((marked.clusters()[2].origin.x - (marked.clusters()[0].advance - 241.0)).abs() < 0.01);
    // The ring of A-ring reaches 39 units above Roboto's ascender: drawn 39 units lower.
    let tall = per("A\u{00C5}", 2048.0);
    let bottom = |i: usize| tall.clusters()[i].ink_bounds.map(|b| b.y + b.height).unwrap();
    assert!((bottom(1) - bottom(0) - 39.0).abs() < 0.5);
    // Whole-paragraph shaping keeps every glyph on the baseline.
    let whole = TextLayoutEngine::layout(&fonts, "A\u{00C5}", 2048.0, Some("Roboto"), None).unwrap();
    let whole_bottom = |i: usize| whole.clusters()[i].ink_bounds.map(|b| b.y + b.height).unwrap();
    assert!((whole_bottom(1) - whole_bottom(0)).abs() < 0.01);
    assert_eq!((tall.shaping(), whole.shaping()), (TextShapingMode::PerCluster, TextShapingMode::WholeParagraph));
}

#[test]
fn a_per_cluster_line_is_never_right_to_left() {
    let Some(fonts) = fonts() else { return };
    let options = TextShapeOptions { family_name: Some("Open Sans".into()), ..TextShapeOptions::default() };
    let whole = TextShape::new(HEBREW, 0.0, 0.0, 40.0, &fonts, options.clone()).unwrap();
    let per = TextShape::new_with_shaping(HEBREW, 0.0, 0.0, 40.0, &fonts, options, TextShapingMode::PerCluster).unwrap();
    assert!(whole.is_right_to_left());
    assert!(!per.is_right_to_left());
    assert_eq!(per.shaping(), TextShapingMode::PerCluster);
    assert_eq!(per.width(), fonts.measure_text_with_shaping(HEBREW, 40.0, &MeasureTextOptions { family_name: Some("Open Sans".into()), ..MeasureTextOptions::default() }, TextShapingMode::PerCluster).unwrap());
}
