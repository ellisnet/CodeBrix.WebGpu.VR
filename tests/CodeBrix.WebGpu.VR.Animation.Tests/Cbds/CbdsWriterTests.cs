using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Captions;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Layout;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Cbds;

// The description writer's paths that the fixtures do not show: live pictures named by handle, refusals with what to
// do, the caption presenter's element, a camera's resting values under combining bindings, text runs with fills.
public class CbdsWriterTests
{
    private static DrawingSession NewSession() => new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(320, 200), Fonts = CbdsFixtureTests.Fonts() });

    // The bytes of record `index` of a section of a blob
    private static ReadOnlySpan<byte> Record(byte[] blob, string tag, int index)
    {
        int sections = (int)BinaryPrimitives.ReadUInt32LittleEndian(blob.AsSpan(8));
        for (int i = 0; i < sections; i++)
        {
            ReadOnlySpan<byte> e = blob.AsSpan(CbdsFormat.HeaderSize + (i * CbdsFormat.TableEntrySize));
            if (Encoding.ASCII.GetString(e.Slice(0, 4)) != tag) { continue; }
            int size = (int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(4));
            int count = (int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(8));
            int offset = (int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(16));
            if (index >= count) { throw new ArgumentOutOfRangeException(nameof(index)); }
            return blob.AsSpan(offset + (index * size), size);
        }
        throw new ArgumentException("No section " + tag);
    }

    private static int Count(byte[] blob, string tag)
    {
        int sections = (int)BinaryPrimitives.ReadUInt32LittleEndian(blob.AsSpan(8));
        for (int i = 0; i < sections; i++)
        {
            ReadOnlySpan<byte> e = blob.AsSpan(CbdsFormat.HeaderSize + (i * CbdsFormat.TableEntrySize));
            if (Encoding.ASCII.GetString(e.Slice(0, 4)) == tag) { return (int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(8)); }
        }
        return 0;
    }

    [Fact]
    public void A_live_picture_is_named_by_its_handle_and_its_writes_change_its_stand_in()
    {
        //Arrange
        using DrawingSession session = NewSession();
        session.ActiveLayer = session.AddLayer("L", Color.White);
        var live = new LivePicture(4, 2);
        var seen = new List<Rectangle>();
        Action<LivePicture, Rectangle> written = (p, r) => { if (ReferenceEquals(p, live)) { seen.Add(r); } };
        LivePicture.Written += written;

        //Act
        try
        {
            live.WriteRegion(new Rectangle(1, 0, 2, 2), new byte[] { 9, 9, 9, 255, 8, 8, 8, 255, 7, 7, 7, 255, 6, 6, 6, 255 });
        }
        finally
        {
            LivePicture.Written -= written;
        }
        session.DrawImage(live.ImageSource, new RectangleF(0, 0, 40, 20));
        byte[] blob = CbdsWriter.Write(session, false, out IReadOnlyList<object> resources);
        ReadOnlySpan<byte> slot = Record(blob, "RSRC", 0);

        //Assert
        seen.Should().Equal(new Rectangle(1, 0, 2, 2));
        live.ToRgba()[4].Should().Be(9);
        live.ImageSource.Width.Should().Be(4);
        BinaryPrimitives.ReadUInt32LittleEndian(slot).Should().Be(CbdsFormat.ResourceLive);
        BinaryPrimitives.ReadUInt64LittleEndian(slot.Slice(8)).Should().Be((ulong)live.Id);
        BinaryPrimitives.ReadUInt32LittleEndian(slot.Slice(28)).Should().Be(0u);
        resources.Should().HaveCount(1);
        resources[0].Should().BeSameAs(live);
        FluentActions.Invoking(() => live.WriteRegion(new Rectangle(3, 0, 2, 1), new byte[8])).Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void An_animated_shape_made_by_a_factory_is_refused_with_what_to_do_instead()
    {
        //Arrange
        using DrawingSession session = NewSession();
        session.ActiveLayer = session.AddLayer("L", Color.White);
        var presenter = new CaptionPresenter(new CaptionTrack(new[] { new CaptionCue(0, 1, "Hi") }), session.Fonts, new DrawingLayout(new Size(320, 200)));
        session.DrawShape(presenter.CreateShape());
        session.DrawShape(new AnimatedShape(t => new CircleShape(10, 10, 5)));

        //Act
        Action write = () => CbdsWriter.Write(session, true, out IReadOnlyList<object> _);

        //Assert
        write.Should().Throw<InvalidOperationException>().WithMessage("*factory*keyframe tracks and bindings*");
        using DrawingSession captions = NewSession();
        captions.ActiveLayer = captions.AddLayer("L", Color.White);
        captions.DrawShape(presenter.CreateShape());
        byte[] blob = CbdsWriter.Write(captions, true, out IReadOnlyList<object> _);
        Count(blob, "KCAP").Should().Be(1, "the presenter's element crosses as captions");
    }

    [Fact]
    public void A_camera_crosses_its_resting_values_under_combining_bindings_and_a_text_run_its_fill()
    {
        //Arrange
        using DrawingSession session = NewSession();
        session.ActiveLayer = session.AddLayer("L", Color.White);
        var camera = new DrawingCamera { Zoom = 2f, Pan = new PointF(10, 20) };
        session.Camera = camera;
        var more = new FloatTrack();
        more.Add(0, 1f).Add(1, 3f);
        session.Animations.Bind(camera, AnimatedProperty.Scale, more, BindingMode.Multiply);
        session.Time = 1;
        TextLayoutResult layout = session.LayoutText(new[] { new TextRunDescriptor("ab", 20) { Fill = new LinearGradientFill(new PointF(0, 0), new PointF(10, 0), Color.Red, Color.Blue) } }, new TextLayoutOptions());
        session.DrawTextBlock(layout, 0, 0);

        //Act
        byte[] blob = CbdsWriter.Write(session, true, out IReadOnlyList<object> _);

        //Assert
        BinaryPrimitives.ReadSingleLittleEndian(Record(blob, "CAMR", 0).Slice(8)).Should().Be(2f, "the zoom at rest, not the multiplied 6");
        BinaryPrimitives.ReadUInt32LittleEndian(Record(blob, "TRUN", 0).Slice(32)).Should().Be(0u, "the run's fill is FILL 0");
        Count(blob, "FILL").Should().Be(1);
    }
}
