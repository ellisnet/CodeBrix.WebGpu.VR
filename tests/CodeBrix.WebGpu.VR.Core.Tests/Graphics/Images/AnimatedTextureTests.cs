using System;
using System.IO;
using System.Runtime.CompilerServices;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Gif;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Images;

/// <summary>
/// An animated texture's frame timing on the CPU: the durations read from a GIF and from the options, and the frame shown
/// after a playback time when looping, ping-ponging or playing once (the native side shows the same frame at the same
/// scene time).
/// </summary>
public class AnimatedTextureTests
{
    private static readonly Rgba32[] Colors = { new Rgba32(255, 0, 0, 255), new Rgba32(0, 255, 0, 255), new Rgba32(0, 0, 255, 255) };

    /// <summary>A 4 x 4 animated GIF: red 100 ms, green 200 ms, blue 300 ms.</summary>
    private static Image<Rgba32> Gif()
    {
        using Image<Rgba32> animation = new Image<Rgba32>(4, 4, Colors[0]);
        animation.Metadata.GetGifMetadata().RepeatCount = 0;
        animation.Frames.RootFrame.Metadata.GetGifMetadata().FrameDelay = 10;
        for (int index = 1; index < Colors.Length; index++)
        {
            using Image<Rgba32> frame = new Image<Rgba32>(4, 4, Colors[index]);
            ImageFrame<Rgba32> added = animation.Frames.AddFrame(frame.Frames.RootFrame);
            added.Metadata.GetGifMetadata().FrameDelay = (index + 1) * 10;
        }

        using MemoryStream stream = new MemoryStream();
        animation.SaveAsGif(stream);
        stream.Position = 0;
        return Image.Load<Rgba32>(stream);
    }

    /// <summary>The C#-side half of an animated texture with these frames (no native texture: only its timing is used).</summary>
    private static AnimatedTexture Timed(AnimationLoopMode mode, params int[] milliseconds)
    {
        AnimatedTexture texture = (AnimatedTexture)RuntimeHelpers.GetUninitializedObject(typeof(AnimatedTexture));
        texture.InitializeFrames(4, 4, Array.ConvertAll(milliseconds, value => TimeSpan.FromMilliseconds(value)), mode);
        return texture;
    }

    [Fact]
    public void gif_delays_become_the_frames_durations()
    {
        //Arrange
        using Image<Rgba32> gif = Gif();

        //Act
        TimeSpan[] durations = AnimatedTexture.ReadDurations(gif, new AnimatedTextureOptions());
        AnimatedTexture texture = (AnimatedTexture)RuntimeHelpers.GetUninitializedObject(typeof(AnimatedTexture));
        texture.InitializeFrames(gif.Width, gif.Height, durations, AnimationLoopMode.Loop);

        //Assert
        texture.FrameCount.Should().Be(3);
        (texture.Width, texture.Height).Should().Be((4, 4));
        texture.GetFrameDuration(0).Should().Be(TimeSpan.FromMilliseconds(100));
        texture.GetFrameDuration(2).Should().Be(TimeSpan.FromMilliseconds(300));
        texture.TotalDuration.Should().Be(TimeSpan.FromMilliseconds(600));
        texture.GetFrameIndex(TimeSpan.FromMilliseconds(50)).Should().Be(0);
        texture.GetFrameIndex(TimeSpan.FromMilliseconds(150)).Should().Be(1);
        texture.GetFrameIndex(TimeSpan.FromMilliseconds(299)).Should().Be(1);
        texture.GetFrameIndex(TimeSpan.FromMilliseconds(450)).Should().Be(2);
        Action outside = () => texture.GetFrameDuration(3);
        outside.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void loop_ping_pong_and_once_pick_the_right_frames()
    {
        //Arrange
        int Frame(AnimationLoopMode mode, int milliseconds) => Timed(mode, 100, 200, 300).GetFrameIndex(TimeSpan.FromMilliseconds(milliseconds));

        //Act
        int looped = Frame(AnimationLoopMode.Loop, 650);

        //Assert
        looped.Should().Be(0);
        Frame(AnimationLoopMode.Loop, 720).Should().Be(1);
        Frame(AnimationLoopMode.Loop, -5).Should().Be(0);
        Frame(AnimationLoopMode.Once, 5000).Should().Be(2);
        Frame(AnimationLoopMode.Once, 599).Should().Be(2);
        Frame(AnimationLoopMode.PingPong, 650).Should().Be(1);
        Frame(AnimationLoopMode.PingPong, 790).Should().Be(1);
        Frame(AnimationLoopMode.PingPong, 810).Should().Be(0);
        Frame(AnimationLoopMode.PingPong, 950).Should().Be(1);
        Timed(AnimationLoopMode.PingPong, 100).GetFrameIndex(TimeSpan.FromSeconds(9)).Should().Be(0);
    }

    [Fact]
    public void option_durations_override_the_file_and_the_default_covers_untimed_frames()
    {
        //Arrange
        using Image<Rgba32> gif = Gif();
        using Image<Rgba32> untimed = new Image<Rgba32>(2, 2, Colors[0]);
        using (Image<Rgba32> second = new Image<Rgba32>(2, 2, Colors[1])) untimed.Frames.AddFrame(second.Frames.RootFrame);

        //Act
        TimeSpan[] overridden = AnimatedTexture.ReadDurations(gif, new AnimatedTextureOptions { FrameDurations = new[] { TimeSpan.FromMilliseconds(30) } });
        TimeSpan[] fallback = AnimatedTexture.ReadDurations(untimed, new AnimatedTextureOptions { DefaultFrameDuration = TimeSpan.FromMilliseconds(70) });

        //Assert
        overridden.Should().Equal(TimeSpan.FromMilliseconds(30), TimeSpan.FromMilliseconds(30), TimeSpan.FromMilliseconds(30));
        fallback.Should().Equal(TimeSpan.FromMilliseconds(70), TimeSpan.FromMilliseconds(70));
    }

    [Fact]
    public void frame_timing_needs_at_least_one_frame_of_positive_duration()
    {
        //Arrange
        AnimatedTexture texture = (AnimatedTexture)RuntimeHelpers.GetUninitializedObject(typeof(AnimatedTexture));

        //Act
        Action none = () => texture.InitializeFrames(1, 1, Array.Empty<TimeSpan>(), AnimationLoopMode.Loop);
        Action zero = () => texture.InitializeFrames(1, 1, new[] { TimeSpan.FromMilliseconds(10), TimeSpan.Zero }, AnimationLoopMode.Loop);

        //Assert
        none.Should().Throw<ArgumentException>();
        zero.Should().Throw<ArgumentException>().WithMessage("*Frame 1*");
        Timed(AnimationLoopMode.Once, 40).GetFrameIndex(TimeSpan.FromSeconds(1)).Should().Be(0);
    }
}
