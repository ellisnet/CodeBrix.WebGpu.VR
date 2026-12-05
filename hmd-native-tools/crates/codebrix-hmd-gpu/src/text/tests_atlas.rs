//! Host tests of the parts of the text facility that need no font: the shelf packer, coverage
//! rasterising of outlines made in the test (squares, a hole, an open contour, a half-pixel
//! offset), the atlas's texel formats, dirty regions, growth that keeps every glyph where it was,
//! its refusals and their messages, the size key, and the rectangle helpers.

use crate::text::atlas::size_key;
use crate::text::packer::ShelfPacker;
use crate::text::{rasterize_outline, AtlasError, AtlasPixelFormat, AtlasRect, GlyphAtlas, GlyphAtlasOptions, GlyphBitmap, GlyphOutline, OutlineCommand};

/// A square contour from (x0, y0) to (x1, y1) in font units, counter-clockwise (y up) unless
/// `reversed`.
fn square(x0: f32, y0: f32, x1: f32, y1: f32, reversed: bool) -> Vec<OutlineCommand> {
    let points = if reversed { [(x0, y0), (x0, y1), (x1, y1), (x1, y0)] } else { [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] };
    let mut commands = vec![OutlineCommand::MoveTo { x: points[0].0, y: points[0].1 }];
    commands.extend(points[1..].iter().map(|&(x, y)| OutlineCommand::LineTo { x, y }));
    commands.push(OutlineCommand::Close);
    commands
}

fn bitmap(width: u32, height: u32) -> GlyphBitmap {
    GlyphBitmap { width, height, left: 1, top: -(height as i32), coverage: (0..width * height).map(|i| (i % 251) as u8 + 1).collect() }
}

fn at(b: &GlyphBitmap, x: u32, y: u32) -> u8 {
    b.coverage[(y * b.width + x) as usize]
}

#[test]
fn the_packer_fills_shelves_from_the_left_and_opens_a_new_one_below() {
    //Arrange
    let mut packer = ShelfPacker::new(100, 100);
    //Act
    let a = packer.place(40, 20);
    let b = packer.place(40, 18);
    let c = packer.place(40, 20);
    let d = packer.place(10, 5);
    //Assert
    assert_eq!(a, Some((0, 0)));
    assert_eq!(b, Some((40, 0)), "a glyph a little lower shares the shelf");
    assert_eq!(c, Some((0, 20)), "the first shelf is full: a new one below");
    assert_eq!(d, Some((0, 40)), "a much smaller glyph opens a shelf of its own");
    assert_eq!(packer.place(101, 1), None);
    assert_eq!(packer.place(1, 101), None);
}

#[test]
fn the_packer_grows_without_moving_what_it_placed() {
    //Arrange
    let mut packer = ShelfPacker::new(32, 32);
    assert_eq!(packer.place(32, 30), Some((0, 0)));
    assert_eq!(packer.place(10, 10), None);
    //Act
    packer.grow(32, 64);
    //Assert
    assert_eq!(packer.size(), (32, 64));
    assert_eq!(packer.place(10, 10), Some((0, 30)));
    packer.clear();
    assert_eq!(packer.place(5, 5), Some((0, 0)));
}

#[test]
fn a_square_is_rasterised_full_inside_with_an_empty_pixel_round_it() {
    //Arrange: a 10 x 10 unit square at (0,0) with 10 units to the em, drawn at 10 pixels
    let outline = GlyphOutline::from_commands(square(0.0, 0.0, 10.0, 10.0, false));
    //Act
    let b = rasterize_outline(&outline, 10.0, 10.0, 0.0);
    //Assert
    assert_eq!((b.width, b.height, b.left, b.top), (12, 12, -1, -11), "one empty pixel on every side; its top 10 pixels above the baseline");
    assert_eq!(b.coverage.len(), 144);
    for y in 0..12 {
        for x in 0..12 {
            let inside = (1..11).contains(&x) && (1..11).contains(&y);
            assert_eq!(at(&b, x, y), if inside { 255 } else { 0 }, "({x}, {y})");
        }
    }
}

#[test]
fn the_winding_direction_does_not_matter_and_a_hole_stays_empty() {
    //Arrange
    let clockwise = GlyphOutline::from_commands(square(0.0, 0.0, 10.0, 10.0, true));
    let mut ring = square(0.0, 0.0, 10.0, 10.0, false);
    ring.extend(square(3.0, 3.0, 7.0, 7.0, true));
    let ring = GlyphOutline::from_commands(ring);
    //Act
    let full = rasterize_outline(&clockwise, 10.0, 10.0, 0.0);
    let holed = rasterize_outline(&ring, 10.0, 10.0, 0.0);
    //Assert
    assert_eq!(at(&full, 5, 5), 255);
    assert_eq!(at(&holed, 2, 2), 255, "the ring");
    assert_eq!(at(&holed, 6, 6), 0, "the hole");
}

#[test]
fn overlapping_contours_of_one_direction_are_covered_once() {
    //Arrange: two overlapping squares wound the same way (non-zero fill)
    let mut commands = square(0.0, 0.0, 6.0, 6.0, false);
    commands.extend(square(3.0, 3.0, 9.0, 9.0, false));
    //Act
    let b = rasterize_outline(&GlyphOutline::from_commands(commands), 10.0, 10.0, 0.0);
    //Assert: font y 4..5 is bitmap row 11 - 5 = 6 below the top
    assert_eq!(at(&b, 5, 6), 255);
}

#[test]
fn an_open_contour_is_closed_and_a_half_pixel_offset_shares_the_edge_columns() {
    //Arrange: the square without its Close and its last line
    let mut open = square(0.0, 0.0, 10.0, 10.0, false);
    open.truncate(4);
    let outline = GlyphOutline::from_commands(open);
    //Act
    let whole = rasterize_outline(&outline, 10.0, 10.0, 0.0);
    let half = rasterize_outline(&outline, 10.0, 10.0, 0.5);
    //Assert
    assert_eq!(at(&whole, 5, 5), 255, "closed by a line back to the start");
    assert_eq!(half.width, 13, "a pixel wider: the ink now spans 11 columns");
    assert_eq!(half.left, -1);
    let row = 5;
    assert!((126..=129).contains(&at(&half, 1, row)), "half the first column: {}", at(&half, 1, row));
    assert_eq!(at(&half, 2, row), 255);
    assert!((126..=129).contains(&at(&half, 11, row)), "half the last column: {}", at(&half, 11, row));
}

#[test]
fn nothing_is_rasterised_without_ink_or_at_a_size_that_cannot_be_drawn() {
    //Arrange
    let outline = GlyphOutline::from_commands(square(0.0, 0.0, 10.0, 10.0, false));
    //Assert
    assert!(rasterize_outline(&GlyphOutline::default(), 10.0, 10.0, 0.0).is_empty());
    for size in [0.0, -3.0, f32::NAN, f32::INFINITY, 5000.0] {
        assert!(rasterize_outline(&outline, 10.0, size, 0.0).is_empty(), "{size}");
    }
    assert!(rasterize_outline(&outline, 0.0, 10.0, 0.0).is_empty());
}

#[test]
fn outline_bounds_include_control_points() {
    //Act
    let outline = GlyphOutline::from_commands(vec![
        OutlineCommand::MoveTo { x: 0.0, y: 0.0 },
        OutlineCommand::QuadTo { cx: 5.0, cy: 20.0, x: 10.0, y: 0.0 },
        OutlineCommand::CurveTo { c0x: 12.0, c0y: -4.0, c1x: -2.0, c1y: -6.0, x: 0.0, y: 0.0 },
        OutlineCommand::Close,
    ]);
    //Assert
    let b = outline.bounds.unwrap();
    assert_eq!((b.min_x, b.min_y, b.max_x, b.max_y), (-2.0, -6.0, 12.0, 20.0));
}

#[test]
fn the_three_texel_formats_hold_the_coverage_and_an_empty_texel_of_their_own() {
    for (format, empty, full) in [
        (AtlasPixelFormat::Rgba8, vec![255u8, 255, 255, 0], vec![255u8, 255, 255, 200]),
        (AtlasPixelFormat::Rgba8Premultiplied, vec![0, 0, 0, 0], vec![200, 200, 200, 200]),
        (AtlasPixelFormat::Alpha8, vec![0], vec![200]),
    ] {
        //Arrange
        let mut atlas = GlyphAtlas::new(GlyphAtlasOptions { width: 16, height: 16, format, ..GlyphAtlasOptions::default() });
        let b = GlyphBitmap { width: 2, height: 1, left: 0, top: -1, coverage: vec![200, 0] };
        //Act
        let placed = atlas.insert(&b).unwrap();
        //Assert
        let bpp = format.bytes_per_pixel() as usize;
        assert_eq!(atlas.pixels().len(), 16 * 16 * bpp);
        assert_eq!(placed.rect, AtlasRect::new(0, 0, 2, 1));
        assert_eq!(&atlas.pixels()[..bpp], &full[..], "{format:?}");
        assert_eq!(&atlas.pixels()[bpp..2 * bpp], &empty[..], "a zero coverage texel is an empty one: {format:?}");
        assert_eq!(&atlas.pixels()[15 * 16 * bpp..15 * 16 * bpp + bpp], &empty[..], "{format:?}");
    }
}

#[test]
fn the_dirty_region_is_the_union_of_what_changed_since_it_was_taken() {
    //Arrange
    let mut atlas = GlyphAtlas::new(GlyphAtlasOptions { width: 64, height: 64, padding: 1, ..GlyphAtlasOptions::default() });
    assert_eq!(atlas.take_dirty(), Some(AtlasRect::new(0, 0, 64, 64)), "a new atlas is dirty all over");
    assert_eq!(atlas.take_dirty(), None);
    let revision = atlas.revision();
    //Act
    let a = atlas.insert(&bitmap(5, 4)).unwrap();
    let b = atlas.insert(&bitmap(3, 4)).unwrap();
    //Assert
    assert_eq!(a.rect, AtlasRect::new(0, 0, 5, 4));
    assert_eq!(b.rect, AtlasRect::new(6, 0, 3, 4), "one texel of padding between glyphs");
    assert_eq!((a.left, a.top), (1, -4));
    assert!(atlas.revision() > revision);
    assert_eq!(atlas.dirty_region(), Some(AtlasRect::new(0, 0, 9, 4)));
    let texels = atlas.region_pixels(atlas.dirty_region().unwrap());
    assert_eq!(texels.len(), 9 * 4 * 4);
    assert_eq!(texels[3], 1, "the first glyph's first coverage byte, as alpha");
    assert_eq!(texels[(6 * 4) + 3], 1, "the second glyph's first coverage byte");
    assert_eq!(atlas.take_dirty(), Some(AtlasRect::new(0, 0, 9, 4)));
    assert_eq!(atlas.take_dirty(), None);
    assert!(atlas.insert(&GlyphBitmap::empty()).unwrap().rect.is_empty(), "a glyph without ink takes no texel");
    assert_eq!(atlas.take_dirty(), None);
}

#[test]
fn the_atlas_grows_taller_then_wider_and_keeps_every_texel_where_it_was() {
    //Arrange
    let mut atlas = GlyphAtlas::new(GlyphAtlasOptions { width: 16, height: 16, max_width: 32, max_height: 32, padding: 0, ..GlyphAtlasOptions::default() });
    let first = atlas.insert(&bitmap(16, 16)).unwrap();
    let before = atlas.region_pixels(first.rect);
    atlas.take_dirty();
    //Act
    let second = atlas.insert(&bitmap(16, 16)).unwrap();
    let after_taller = atlas.size();
    let dirty = atlas.take_dirty();
    let third = atlas.insert(&bitmap(16, 16)).unwrap();
    //Assert
    assert_eq!(after_taller, (16, 32));
    assert_eq!(dirty, Some(AtlasRect::new(0, 0, 16, 32)), "after a growth the whole atlas is dirty");
    assert_eq!(second.rect, AtlasRect::new(0, 16, 16, 16));
    assert_eq!(atlas.size(), (32, 32));
    assert_eq!(third.rect.x, 16);
    assert_eq!(atlas.region_pixels(first.rect), before, "the first glyph did not move");
    assert_eq!(atlas.pixels().len(), 32 * 32 * 4);
}

#[test]
fn a_full_atlas_and_a_glyph_too_large_are_refused_with_what_to_do() {
    //Arrange
    let mut atlas = GlyphAtlas::new(GlyphAtlasOptions { width: 16, height: 16, max_width: 16, max_height: 16, padding: 0, ..GlyphAtlasOptions::default() });
    atlas.insert(&bitmap(16, 16)).unwrap();
    //Act
    let full = atlas.insert(&bitmap(2, 2)).unwrap_err();
    let large = atlas.insert(&bitmap(17, 2)).unwrap_err();
    //Assert
    assert!(matches!(full, AtlasError::Full { width: 16, height: 16, .. }), "{full:?}");
    assert!(full.to_string().contains("clear() it"), "{full}");
    assert!(matches!(large, AtlasError::GlyphTooLarge { width: 17, .. }), "{large:?}");
    assert!(large.to_string().contains("smaller size"), "{large}");
    atlas.clear();
    assert_eq!(atlas.glyph_count(), 0);
    assert_eq!(atlas.insert(&bitmap(2, 2)).unwrap().rect, AtlasRect::new(0, 0, 2, 2), "room again after clear()");
}

#[test]
fn insert_bitmap_packs_a_bitmap_of_the_callers_own_without_keeping_it_under_a_key() {
    //Arrange
    let mut atlas = GlyphAtlas::new(GlyphAtlasOptions { width: 16, height: 16, max_width: 16, max_height: 16, padding: 0, format: AtlasPixelFormat::Alpha8, ..GlyphAtlasOptions::default() });
    let own = rasterize_outline(&GlyphOutline::from_commands(square(0.0, 0.0, 4.0, 4.0, false)), 1.0, 1.0, 0.0);
    atlas.take_dirty();
    //Act
    let placed = atlas.insert_bitmap(&own).unwrap();
    let empty = atlas.insert_bitmap(&GlyphBitmap { width: 0, height: 0, left: 3, top: -2, coverage: Vec::new() }).unwrap();
    let full = atlas.insert_bitmap(&bitmap(16, 16)).unwrap_err();
    //Assert
    assert_eq!(placed.rect, AtlasRect::new(0, 0, own.width, own.height));
    assert_eq!((placed.left, placed.top), (own.left, own.top));
    assert_eq!(atlas.region_pixels(placed.rect), own.coverage, "the caller's coverage, texel for texel");
    assert_eq!(atlas.take_dirty(), Some(placed.rect), "its texels are dirty, as any glyph's");
    assert_eq!(atlas.glyph_count(), 0, "the atlas keeps no key for it");
    assert!(empty.rect.is_empty() && (empty.left, empty.top) == (3, -2), "an empty bitmap takes no room: {empty:?}");
    assert!(matches!(full, AtlasError::Full { .. }), "{full:?}");
}

#[test]
fn the_options_are_kept_within_their_limits() {
    //Act
    let atlas = GlyphAtlas::new(GlyphAtlasOptions { width: 1, height: 0, max_width: 4, max_height: 4, subpixel_positions: 9, ..GlyphAtlasOptions::default() });
    //Assert
    assert_eq!(atlas.size(), (16, 16));
    assert_eq!((atlas.options().max_width, atlas.options().max_height), (16, 16));
    assert_eq!(atlas.options().subpixel_positions, 4);
    assert_eq!(GlyphAtlas::new(GlyphAtlasOptions { subpixel_positions: 0, ..GlyphAtlasOptions::default() }).options().subpixel_positions, 1);
}

#[test]
fn sizes_are_kept_to_the_nearest_sixty_fourth_of_a_pixel() {
    assert_eq!(size_key(16.0), Some(1024));
    assert_eq!(size_key(16.004), Some(1024));
    assert_eq!(size_key(16.01), Some(1025));
    assert_eq!(size_key(0.001), Some(1), "a tiny size still has a key");
    for size in [0.0, -1.0, f32::NAN, 2049.0] {
        assert_eq!(size_key(size), None, "{size}");
    }
}

#[test]
fn rectangles_join_and_give_texture_coordinates() {
    //Arrange
    let a = AtlasRect::new(2, 3, 4, 5);
    let b = AtlasRect::new(10, 1, 2, 2);
    //Assert
    assert_eq!(a.union(&b), AtlasRect::new(2, 1, 10, 7));
    assert_eq!(a.union(&AtlasRect::default()), a);
    assert_eq!(AtlasRect::default().union(&b), b);
    assert_eq!(AtlasRect::new(64, 32, 64, 32).uv(256, 128), (0.25, 0.25, 0.5, 0.5));
}
