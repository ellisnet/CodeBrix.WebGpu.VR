//! `DrawingWipeProfile`: how the soft band of a wipe or an iris ramps (C# `DrawingWipeProfile`).

/// How the soft band of a wipe, an angled wipe or an iris ([`DrawingTransition`](crate::planes::DrawingTransition))
/// ramps from the incoming frame to the outgoing one (C# `DrawingWipeProfile`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DrawingWipeProfile {
    /// A straight ramp across the band (the four-direction wipes' original edge; the default).
    #[default]
    Linear = 0,
    /// A smoothstep ramp, `w * w * (3 - 2 * w)` of the straight one: no visible start or end of the band.
    Smooth = 1,
}
