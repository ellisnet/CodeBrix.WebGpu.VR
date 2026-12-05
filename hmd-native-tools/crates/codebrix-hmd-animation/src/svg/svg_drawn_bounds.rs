//! `SvgDrawList::drawn_bounds` (Not in C#): the box of what a walked scene actually DRAWS, in the
//! walk's output coordinates - fills by their geometry, strokes by their expanded outline (width,
//! caps, joins and dashes), images by their box - kept inside the clips and mask regions around
//! them, grown by a blur's reach, a filtered group by its filter region, and leaving out the
//! content of masks (a mask is not drawn).
//! [`DrawingSvg::drawn_bounds`](crate::svg::DrawingSvg::drawn_bounds) and
//! [`DrawingSvg::natural_source`](crate::svg::DrawingSvg::natural_source) stand on it.

use kurbo::{Affine, BezPath, Rect, Shape, StrokeOpts};

use crate::svg::svg_draw_command::{SvgClipShape, SvgDrawCommand, SvgDrawList};

/// A blur's reach, in standard deviations: what a Gaussian spreads beyond this is invisible.
const BLUR_REACH_SIGMAS: f64 = 3.0;

/// The precision the stroke outlines are expanded to, in output units.
const STROKE_BOUNDS_TOLERANCE: f64 = 0.01;

/// One open group, clip or mask of the list while it is measured.
#[derive(Default)]
struct Frame {
    /// What was drawn inside it so far.
    drawn: Option<Rect>,
    /// The region it shows at most (a clip's shapes, a mask's region); None: no limit.
    limit: Option<Rect>,
    /// True for a clip that shows nothing (no shapes, or shapes with no area).
    shows_nothing: bool,
    /// How far its content spreads beyond what was drawn (a blur), in output units.
    grow: f64,
    /// True for a mask's content: drawn into the mask, not onto the drawing.
    is_mask: bool,
    /// A filtered group's filter region (output coordinates): what the filter can paint.
    filter_region: Option<Rect>,
}

fn join(a: Option<Rect>, b: Rect) -> Option<Rect> {
    Some(match a {
        Some(a) => a.union(b),
        None => b,
    })
}

/// The uniform scale a transform applies to lengths (the square root of its determinant).
fn length_scale(t: Affine) -> f64 {
    t.determinant().abs().sqrt()
}

/// The box of `path` under `transform`: exact for an axis-aligned transform, and through the
/// transformed path otherwise (a rotated box is larger than the rotated path's).
fn transformed_box(path: &BezPath, transform: Affine) -> Rect {
    let [_, b, c, _, _, _] = transform.as_coeffs();
    if b == 0.0 && c == 0.0 {
        transform.transform_rect_bbox(path.bounding_box())
    } else {
        (transform * path.clone()).bounding_box()
    }
}

fn clip_limit(shapes: &[SvgClipShape]) -> Option<Rect> {
    let mut out: Option<Rect> = None;
    for s in shapes {
        let r = transformed_box(&s.path, s.transform);
        if r.width() > 0.0 && r.height() > 0.0 {
            out = join(out, r);
        }
    }
    out
}

/// Closes a frame: its drawing, grown by its reach and kept inside its limit, joined into the
/// frame around it.
fn close(frame: Frame, parent: &mut Frame) {
    if frame.is_mask || frame.shows_nothing {
        return;
    }
    // A filter paints its region at most (a flood or turbulence paints it all).
    let drawn = match frame.filter_region {
        Some(region) => Some(region),
        None => frame.drawn,
    };
    let Some(mut drawn) = drawn else { return };
    if frame.grow > 0.0 {
        drawn = drawn.inflate(frame.grow, frame.grow);
    }
    if let Some(limit) = frame.limit {
        drawn = drawn.intersect(limit);
        if !(drawn.width() > 0.0 && drawn.height() > 0.0) {
            return;
        }
    }
    parent.drawn = join(parent.drawn, drawn);
}

impl SvgDrawList {
    /// The axis-aligned box of what the list DRAWS, in the walk's output coordinates (Not in C#):
    /// every fill by its geometry, every stroke by its expanded outline (width, caps, joins and
    /// dashes; a non-scaling stroke by half its width around its path, as if one drawing unit
    /// were one output unit), every image by its box; kept inside the clips and mask regions
    /// around them (by their boxes, so the result can be a little larger than the ink, never
    /// smaller), grown by a blur's reach (three standard deviations), and without the content of
    /// masks. None when it draws nothing. A fill with no area (a straight line) draws nothing.
    pub fn drawn_bounds(&self) -> Option<Rect> {
        let mut stack: Vec<Frame> = vec![Frame::default()];
        for command in &self.commands {
            match command {
                SvgDrawCommand::PushGroup { blur_std_deviation, transform, .. } => {
                    let grow = blur_std_deviation.map(|s| BLUR_REACH_SIGMAS * s.max(0.0) as f64 * length_scale(*transform)).unwrap_or(0.0);
                    stack.push(Frame { grow, ..Frame::default() });
                }
                SvgDrawCommand::PushFilter { filter, transform } => {
                    stack.push(Frame { filter_region: Some(transform.transform_rect_bbox(filter.region)), ..Frame::default() });
                }
                SvgDrawCommand::PushClip { shapes } => {
                    let limit = clip_limit(shapes);
                    stack.push(Frame { limit, shows_nothing: limit.is_none(), ..Frame::default() });
                }
                SvgDrawCommand::Fill { path, transform, .. } => {
                    let r = transformed_box(path, *transform);
                    if r.width() > 0.0 && r.height() > 0.0 {
                        let top = stack.last_mut().expect("the root frame stays");
                        top.drawn = join(top.drawn, r);
                    }
                }
                SvgDrawCommand::Stroke { path, transform, stroke, .. } => {
                    let r = if stroke.non_scaling {
                        let half = stroke.width.max(0.0) as f64 / 2.0;
                        transformed_box(path, *transform).inflate(half, half)
                    } else {
                        let scale = length_scale(*transform);
                        let tolerance = if scale > 0.0 { STROKE_BOUNDS_TOLERANCE / scale } else { STROKE_BOUNDS_TOLERANCE };
                        let outline = kurbo::stroke(path.iter(), &stroke.to_kurbo(), &StrokeOpts::default(), tolerance);
                        transformed_box(&outline, *transform)
                    };
                    if r.width() > 0.0 || r.height() > 0.0 {
                        let top = stack.last_mut().expect("the root frame stays");
                        top.drawn = join(top.drawn, r);
                    }
                }
                SvgDrawCommand::Image { size, transform, .. } => {
                    let r = transform.transform_rect_bbox(Rect::new(0.0, 0.0, size.0, size.1));
                    if r.width() > 0.0 && r.height() > 0.0 {
                        let top = stack.last_mut().expect("the root frame stays");
                        top.drawn = join(top.drawn, r);
                    }
                }
                SvgDrawCommand::MaskBegin { rect, transform, .. } => {
                    // The mask keeps the group's content inside its region at most.
                    let region = transform.transform_rect_bbox(*rect);
                    let top = stack.last_mut().expect("the root frame stays");
                    top.limit = Some(match top.limit {
                        Some(l) => l.intersect(region),
                        None => region,
                    });
                    stack.push(Frame { is_mask: true, ..Frame::default() });
                }
                SvgDrawCommand::MaskEnd | SvgDrawCommand::Pop => {
                    if stack.len() > 1 {
                        let frame = stack.pop().expect("more than the root");
                        close(frame, stack.last_mut().expect("the root frame stays"));
                    }
                }
            }
        }
        // A list is always balanced; close anything left open all the same.
        while stack.len() > 1 {
            let frame = stack.pop().expect("more than the root");
            close(frame, stack.last_mut().expect("the root frame stays"));
        }
        stack.pop().and_then(|root| root.drawn)
    }
}
