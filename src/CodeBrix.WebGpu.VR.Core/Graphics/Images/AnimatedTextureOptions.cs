using System;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Options for making an <see cref="AnimatedTexture" /> (<c>GraphicsContext.CreateAnimatedTexture</c> and its siblings).</summary>
/// <remarks>Where the frames live on the GPU is the native side's choice: every frame is uploaded once.</remarks>
public sealed class AnimatedTextureOptions
{
    /// <summary>How playback continues after the last frame. Default <see cref="AnimationLoopMode.Loop" />.</summary>
    public AnimationLoopMode LoopMode { get; set; } = AnimationLoopMode.Loop;

    /// <summary>The colour space of the frames. Default <see cref="TextureColorSpace.Srgb" />.</summary>
    public TextureColorSpace ColorSpace { get; set; } = TextureColorSpace.Srgb;

    /// <summary>True for mipmaps on every frame (made natively). Default false.</summary>
    public bool Mipmaps { get; set; }

    /// <summary>True to premultiply colour by alpha once, while loading. Default false.</summary>
    public bool PremultiplyAlpha { get; set; }

    /// <summary>The duration of frames whose file carries no timing (and of every frame of a source other than GIF or JPEG XL). Default 100 ms.</summary>
    public TimeSpan DefaultFrameDuration { get; set; } = TimeSpan.FromMilliseconds(100);

    /// <summary>Per-frame durations that replace the file's timing (null = use the file's). Shorter arrays repeat their last value.</summary>
    public TimeSpan[] FrameDurations { get; set; }

    /// <summary>A label, or null.</summary>
    public string Label { get; set; }
}
