//! `LottieFillRule`: how a fill of the draw list decides what is inside its path (Lottie `r` of a
//! fill or a gradient fill).

/// How a fill decides what is inside a path whose parts overlap or cross themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LottieFillRule {
    /// Lottie `r` 1 (and the default): a point is inside when the path winds round it a
    /// non-zero number of times, so overlapping parts are all filled.
    #[default]
    NonZero,
    /// Lottie `r` 2: a point is inside when a line from it crosses the path an odd number of
    /// times, so a part inside another (or where a path crosses itself) is a hole.
    EvenOdd,
}

impl LottieFillRule {
    /// The rule as the renderer's (peniko's) fill style.
    pub fn to_peniko(self) -> peniko::Fill {
        match self {
            LottieFillRule::NonZero => peniko::Fill::NonZero,
            LottieFillRule::EvenOdd => peniko::Fill::EvenOdd,
        }
    }
}
