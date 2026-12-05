//! The enumerations of a CBDS blob: each field holds the NUMERIC VALUE of the C# enum member of the same name
//! (CodeBrix.WebGpu.VR.Animation; GENERATED from the C# sources, the two member lists compared by name) and is
//! mapped here to the crate's enum. A value with no counterpart here is refused with the C# member's name.

use super::reader::CbdsError;

/// `StepPosition` from its C# value.
pub(crate) fn step_position(value: u32, field: &str) -> Result<crate::animation::StepPosition, CbdsError> {
    match value {
        0 => Ok(crate::animation::StepPosition::End),
        1 => Ok(crate::animation::StepPosition::Start),
        2 => Ok(crate::animation::StepPosition::None),
        3 => Ok(crate::animation::StepPosition::Both),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a StepPosition value"))),
    }
}

/// `TextUnit` from its C# value.
pub(crate) fn text_unit(value: u32, field: &str) -> Result<crate::text::TextUnit, CbdsError> {
    match value {
        0 => Ok(crate::text::TextUnit::Character),
        1 => Ok(crate::text::TextUnit::Word),
        2 => Ok(crate::text::TextUnit::Line),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a TextUnit value"))),
    }
}

/// `SessionBlendMode` from its C# value.
pub(crate) fn session_blend_mode(value: u32, field: &str) -> Result<crate::SessionBlendMode, CbdsError> {
    match value {
        0 => Ok(crate::SessionBlendMode::Normal),
        1 => Ok(crate::SessionBlendMode::Multiply),
        2 => Ok(crate::SessionBlendMode::Screen),
        3 => Ok(crate::SessionBlendMode::Overlay),
        4 => Ok(crate::SessionBlendMode::Darken),
        5 => Ok(crate::SessionBlendMode::Lighten),
        6 => Ok(crate::SessionBlendMode::Add),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a SessionBlendMode value"))),
    }
}

/// `PathStrokeCap` from its C# value.
pub(crate) fn path_stroke_cap(value: u32, field: &str) -> Result<crate::paths::PathStrokeCap, CbdsError> {
    match value {
        0 => Ok(crate::paths::PathStrokeCap::Round),
        1 => Ok(crate::paths::PathStrokeCap::Butt),
        2 => Ok(crate::paths::PathStrokeCap::Square),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a PathStrokeCap value"))),
    }
}

/// `PathStrokeJoin` from its C# value.
pub(crate) fn path_stroke_join(value: u32, field: &str) -> Result<crate::paths::PathStrokeJoin, CbdsError> {
    match value {
        0 => Ok(crate::paths::PathStrokeJoin::Round),
        1 => Ok(crate::paths::PathStrokeJoin::Miter),
        2 => Ok(crate::paths::PathStrokeJoin::Bevel),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a PathStrokeJoin value"))),
    }
}

/// `StrokeWidthMode` from its C# value.
pub(crate) fn stroke_width_mode(value: u32, field: &str) -> Result<crate::paths::StrokeWidthMode, CbdsError> {
    match value {
        0 => Ok(crate::paths::StrokeWidthMode::ScalesWithElement),
        1 => Ok(crate::paths::StrokeWidthMode::Fixed),
        2 => Ok(crate::paths::StrokeWidthMode::OutputPixels),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a StrokeWidthMode value"))),
    }
}

/// `PathFillRule` from its C# value.
pub(crate) fn path_fill_rule(value: u32, field: &str) -> Result<crate::paths::PathFillRule, CbdsError> {
    match value {
        0 => Ok(crate::paths::PathFillRule::NonZero),
        1 => Ok(crate::paths::PathFillRule::EvenOdd),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a PathFillRule value"))),
    }
}

/// `GradientSpread` from its C# value.
pub(crate) fn gradient_spread(value: u32, field: &str) -> Result<crate::fills::GradientSpread, CbdsError> {
    match value {
        0 => Ok(crate::fills::GradientSpread::Pad),
        1 => Ok(crate::fills::GradientSpread::Repeat),
        2 => Ok(crate::fills::GradientSpread::Reflect),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a GradientSpread value"))),
    }
}

/// `ColorInterpolation` from its C# value.
pub(crate) fn color_interpolation(value: u32, field: &str) -> Result<crate::painting::ColorInterpolation, CbdsError> {
    match value {
        0 => Ok(crate::painting::ColorInterpolation::Srgb),
        1 => Ok(crate::painting::ColorInterpolation::LinearRgb),
        2 => Ok(crate::painting::ColorInterpolation::Oklab),
        3 => Ok(crate::painting::ColorInterpolation::Oklch),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a ColorInterpolation value"))),
    }
}

/// `ShadowDirection` from its C# value.
pub(crate) fn shadow_direction(value: u32, field: &str) -> Result<crate::effects::ShadowDirection, CbdsError> {
    match value {
        0 => Ok(crate::effects::ShadowDirection::FixedInScene),
        1 => Ok(crate::effects::ShadowDirection::RotatesWithElement),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a ShadowDirection value"))),
    }
}

/// `TextAlign` from its C# value.
pub(crate) fn text_align(value: u32, field: &str) -> Result<crate::text::TextAlign, CbdsError> {
    match value {
        0 => Ok(crate::text::TextAlign::Left),
        1 => Ok(crate::text::TextAlign::Center),
        2 => Ok(crate::text::TextAlign::Right),
        3 => Ok(crate::text::TextAlign::Justify),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a TextAlign value"))),
    }
}

/// `TextVerticalAlign` from its C# value.
pub(crate) fn text_vertical_align(value: u32, field: &str) -> Result<crate::text::TextVerticalAlign, CbdsError> {
    match value {
        0 => Ok(crate::text::TextVerticalAlign::Top),
        1 => Ok(crate::text::TextVerticalAlign::Center),
        2 => Ok(crate::text::TextVerticalAlign::Bottom),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a TextVerticalAlign value"))),
    }
}

/// `TextTrimming` from its C# value.
pub(crate) fn text_trimming(value: u32, field: &str) -> Result<crate::text::TextTrimming, CbdsError> {
    match value {
        0 => Ok(crate::text::TextTrimming::None),
        1 => Ok(crate::text::TextTrimming::CharacterEllipsis),
        2 => Ok(crate::text::TextTrimming::WordEllipsis),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a TextTrimming value"))),
    }
}

/// `MissingCharacterMode` from its C# value.
pub(crate) fn missing_character_mode(value: u32, field: &str) -> Result<crate::text::MissingCharacterMode, CbdsError> {
    match value {
        0 => Ok(crate::text::MissingCharacterMode::FontDefault),
        1 => Ok(crate::text::MissingCharacterMode::ShowTofu),
        2 => Ok(crate::text::MissingCharacterMode::Blank),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a MissingCharacterMode value"))),
    }
}

/// `ImageSampling` from its C# value.
pub(crate) fn image_sampling(value: u32, field: &str) -> Result<crate::images::ImageSampling, CbdsError> {
    match value {
        0 => Ok(crate::images::ImageSampling::Linear),
        1 => Ok(crate::images::ImageSampling::Nearest),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a ImageSampling value"))),
    }
}

/// `SpritePlayback` from its C# value.
pub(crate) fn sprite_playback(value: u32, field: &str) -> Result<crate::images::SpritePlayback, CbdsError> {
    match value {
        0 => Ok(crate::images::SpritePlayback::Loop),
        1 => Ok(crate::images::SpritePlayback::PingPong),
        2 => Ok(crate::images::SpritePlayback::Hold),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a SpritePlayback value"))),
    }
}

/// `EasingKind` from its C# value.
pub(crate) fn easing_kind(value: u32, field: &str) -> Result<crate::animation::EasingKind, CbdsError> {
    match value {
        0 => Ok(crate::animation::EasingKind::Linear),
        1 => Ok(crate::animation::EasingKind::SmoothStep),
        2 => Ok(crate::animation::EasingKind::SmootherStep),
        10 => Ok(crate::animation::EasingKind::QuadIn),
        11 => Ok(crate::animation::EasingKind::QuadOut),
        12 => Ok(crate::animation::EasingKind::QuadInOut),
        20 => Ok(crate::animation::EasingKind::CubicIn),
        21 => Ok(crate::animation::EasingKind::CubicOut),
        22 => Ok(crate::animation::EasingKind::CubicInOut),
        30 => Ok(crate::animation::EasingKind::QuartIn),
        31 => Ok(crate::animation::EasingKind::QuartOut),
        32 => Ok(crate::animation::EasingKind::QuartInOut),
        40 => Ok(crate::animation::EasingKind::QuintIn),
        41 => Ok(crate::animation::EasingKind::QuintOut),
        42 => Ok(crate::animation::EasingKind::QuintInOut),
        50 => Ok(crate::animation::EasingKind::SineIn),
        51 => Ok(crate::animation::EasingKind::SineOut),
        52 => Ok(crate::animation::EasingKind::SineInOut),
        60 => Ok(crate::animation::EasingKind::ExpoIn),
        61 => Ok(crate::animation::EasingKind::ExpoOut),
        62 => Ok(crate::animation::EasingKind::ExpoInOut),
        70 => Ok(crate::animation::EasingKind::CircIn),
        71 => Ok(crate::animation::EasingKind::CircOut),
        72 => Ok(crate::animation::EasingKind::CircInOut),
        80 => Ok(crate::animation::EasingKind::BackIn),
        81 => Ok(crate::animation::EasingKind::BackOut),
        82 => Ok(crate::animation::EasingKind::BackInOut),
        90 => Ok(crate::animation::EasingKind::ElasticIn),
        91 => Ok(crate::animation::EasingKind::ElasticOut),
        92 => Ok(crate::animation::EasingKind::ElasticInOut),
        100 => Ok(crate::animation::EasingKind::BounceIn),
        101 => Ok(crate::animation::EasingKind::BounceOut),
        102 => Ok(crate::animation::EasingKind::BounceInOut),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a EasingKind value"))),
    }
}

/// `TrackLoopMode` from its C# value.
pub(crate) fn track_loop_mode(value: u32, field: &str) -> Result<crate::animation::TrackLoopMode, CbdsError> {
    match value {
        0 => Ok(crate::animation::TrackLoopMode::Hold),
        1 => Ok(crate::animation::TrackLoopMode::Loop),
        2 => Ok(crate::animation::TrackLoopMode::PingPong),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a TrackLoopMode value"))),
    }
}

/// `AnimatedProperty` from its C# value.
pub(crate) fn animated_property(value: u32, field: &str) -> Result<crate::models::AnimatedProperty, CbdsError> {
    match value {
        0 => Ok(crate::models::AnimatedProperty::Position),
        1 => Ok(crate::models::AnimatedProperty::Anchor),
        2 => Ok(crate::models::AnimatedProperty::Rotation),
        3 => Ok(crate::models::AnimatedProperty::Scale),
        4 => Ok(crate::models::AnimatedProperty::ScaleX),
        5 => Ok(crate::models::AnimatedProperty::ScaleY),
        6 => Ok(crate::models::AnimatedProperty::Opacity),
        7 => Ok(crate::models::AnimatedProperty::Color),
        8 => Ok(crate::models::AnimatedProperty::TrimStart),
        9 => Ok(crate::models::AnimatedProperty::TrimEnd),
        10 => Ok(crate::models::AnimatedProperty::TrimOffset),
        11 => Ok(crate::models::AnimatedProperty::MorphFraction),
        12 => Ok(crate::models::AnimatedProperty::FrameIndex),
        13 => Ok(crate::models::AnimatedProperty::Tint),
        14 => Ok(crate::models::AnimatedProperty::BlurRadius),
        15 => Ok(crate::models::AnimatedProperty::ShadowOffset),
        16 => Ok(crate::models::AnimatedProperty::ShadowBlurRadius),
        17 => Ok(crate::models::AnimatedProperty::ShadowColor),
        18 => Ok(crate::models::AnimatedProperty::GlowRadius),
        19 => Ok(crate::models::AnimatedProperty::GlowColor),
        20 => Ok(crate::models::AnimatedProperty::RevealFraction),
        21 => Ok(crate::models::AnimatedProperty::RevealCount),
        22 => Ok(crate::models::AnimatedProperty::IsVisible),
        23 => Ok(crate::models::AnimatedProperty::Progress),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a AnimatedProperty value"))),
    }
}

/// `BindingMode` from its C# value.
pub(crate) fn binding_mode(value: u32, field: &str) -> Result<crate::models::BindingMode, CbdsError> {
    match value {
        0 => Ok(crate::models::BindingMode::Replace),
        1 => Ok(crate::models::BindingMode::Add),
        2 => Ok(crate::models::BindingMode::Multiply),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a BindingMode value"))),
    }
}

/// `StaggerOrder` from its C# value.
pub(crate) fn stagger_order(value: u32, field: &str) -> Result<crate::models::StaggerOrder, CbdsError> {
    match value {
        0 => Ok(crate::models::StaggerOrder::Forward),
        1 => Ok(crate::models::StaggerOrder::Reverse),
        2 => Ok(crate::models::StaggerOrder::CenterOut),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a StaggerOrder value"))),
    }
}

/// `DrawingTransitionKind` from its C# value.
pub(crate) fn drawing_transition_kind(value: u32, field: &str) -> Result<crate::planes::DrawingTransitionKind, CbdsError> {
    match value {
        0 => Ok(crate::planes::DrawingTransitionKind::Dissolve),
        1 => Ok(crate::planes::DrawingTransitionKind::Wipe),
        2 => Ok(crate::planes::DrawingTransitionKind::Slide),
        3 => Ok(crate::planes::DrawingTransitionKind::Push),
        4 => Ok(crate::planes::DrawingTransitionKind::FadeThroughColor),
        5 => Ok(crate::planes::DrawingTransitionKind::AngledWipe),
        6 => Ok(crate::planes::DrawingTransitionKind::Iris),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DrawingTransitionKind value"))),
    }
}

/// `DrawingTransitionDirection` from its C# value.
pub(crate) fn drawing_transition_direction(value: u32, field: &str) -> Result<crate::planes::DrawingTransitionDirection, CbdsError> {
    match value {
        0 => Ok(crate::planes::DrawingTransitionDirection::Left),
        1 => Ok(crate::planes::DrawingTransitionDirection::Right),
        2 => Ok(crate::planes::DrawingTransitionDirection::Up),
        3 => Ok(crate::planes::DrawingTransitionDirection::Down),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DrawingTransitionDirection value"))),
    }
}

/// `DebugOverlayCorner` from its C# value.
pub(crate) fn debug_overlay_corner(value: u32, field: &str) -> Result<crate::rendering::DebugOverlayCorner, CbdsError> {
    match value {
        0 => Ok(crate::rendering::DebugOverlayCorner::TopLeft),
        1 => Ok(crate::rendering::DebugOverlayCorner::TopRight),
        2 => Ok(crate::rendering::DebugOverlayCorner::BottomLeft),
        3 => Ok(crate::rendering::DebugOverlayCorner::BottomRight),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DebugOverlayCorner value"))),
    }
}

/// `DrawingNoiseKind` from its C# value.
pub(crate) fn drawing_noise_kind(value: u32, field: &str) -> Result<crate::planes::DrawingNoiseKind, CbdsError> {
    match value {
        0 => Ok(crate::planes::DrawingNoiseKind::Value),
        1 => Ok(crate::planes::DrawingNoiseKind::Gradient),
        2 => Ok(crate::planes::DrawingNoiseKind::Caustics),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DrawingNoiseKind value"))),
    }
}

/// `PaletteMode` from its C# value.
pub(crate) fn palette_mode(value: u32, field: &str) -> Result<crate::painting::PaletteMode, CbdsError> {
    match value {
        0 => Ok(crate::painting::PaletteMode::Nearest),
        1 => Ok(crate::painting::PaletteMode::MixOfTwo),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a PaletteMode value"))),
    }
}

/// `DrawingSvgAspect` from its C# value.
pub(crate) fn drawing_svg_aspect(value: u32, field: &str) -> Result<crate::svg::DrawingSvgAspect, CbdsError> {
    match value {
        0 => Ok(crate::svg::DrawingSvgAspect::Meet),
        1 => Ok(crate::svg::DrawingSvgAspect::Slice),
        2 => Ok(crate::svg::DrawingSvgAspect::Stretch),
        3 => Ok(crate::svg::DrawingSvgAspect::None),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DrawingSvgAspect value"))),
    }
}

/// `DrawingLottieAspect` from its C# value.
pub(crate) fn drawing_lottie_aspect(value: u32, field: &str) -> Result<crate::lottie::DrawingLottieAspect, CbdsError> {
    match value {
        0 => Ok(crate::lottie::DrawingLottieAspect::Meet),
        1 => Ok(crate::lottie::DrawingLottieAspect::Slice),
        2 => Ok(crate::lottie::DrawingLottieAspect::Stretch),
        3 => Ok(crate::lottie::DrawingLottieAspect::None),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DrawingLottieAspect value"))),
    }
}

/// `LottiePlayback` from its C# value.
pub(crate) fn lottie_playback(value: u32, field: &str) -> Result<crate::lottie::LottiePlayback, CbdsError> {
    match value {
        0 => Ok(crate::lottie::LottiePlayback::Loop),
        1 => Ok(crate::lottie::LottiePlayback::PingPong),
        2 => Ok(crate::lottie::LottiePlayback::Hold),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a LottiePlayback value"))),
    }
}

/// `LayoutReference` from its C# value.
pub(crate) fn layout_reference(value: u32, field: &str) -> Result<crate::layout::LayoutReference, CbdsError> {
    match value {
        0 => Ok(crate::layout::LayoutReference::Frame),
        1 => Ok(crate::layout::LayoutReference::SafeArea),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a LayoutReference value"))),
    }
}

/// `DrawingWipeProfile` from its C# value.
pub(crate) fn drawing_wipe_profile(value: u32, field: &str) -> Result<crate::planes::DrawingWipeProfile, CbdsError> {
    match value {
        0 => Ok(crate::planes::DrawingWipeProfile::Linear),
        1 => Ok(crate::planes::DrawingWipeProfile::Smooth),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a DrawingWipeProfile value"))),
    }
}

/// `TextShapingMode` from its C# value.
pub(crate) fn text_shaping_mode(value: u32, field: &str) -> Result<crate::text::TextShapingMode, CbdsError> {
    match value {
        0 => Ok(crate::text::TextShapingMode::WholeParagraph),
        1 => Ok(crate::text::TextShapingMode::PerCluster),
        _ => Err(CbdsError::new(format!("{field}: {value} is not a TextShapingMode value"))),
    }
}
