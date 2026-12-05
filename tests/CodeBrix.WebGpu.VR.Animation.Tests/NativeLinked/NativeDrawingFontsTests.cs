using System;
using System.Runtime.CompilerServices;
using CodeBrix.WebGpu.VR.Animation.Native.Linked;
using CodeBrix.WebGpu.VR.Animation.Tests.Cbds;
using CodeBrix.WebGpu.VR.Animation.Text;
using CodeBrix.WebGpu.VR.Interop;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// Covers the native drawing fonts of a font registry: made once per registration, and destroyed natively when the
/// registration's font bytes are collected.
/// </summary>
public class NativeDrawingFontsTests
{
    [Fact]
    public void A_registration_is_made_into_one_native_font_and_asked_again_gives_the_same()
    {
        //Arrange
        FontRegistry fonts = CbdsFixtureTests.Fonts();

        //Act
        ulong[] first = NativeDrawingFonts.Of(fonts);
        ulong[] again = NativeDrawingFonts.Of(fonts);

        //Assert
        first.Length.Should().Be(2);
        again.Should().Equal(first);
        first[0].Should().NotBe(first[1]);
        GC.KeepAlive(fonts);
    }

    [Fact]
    public void The_native_fonts_go_when_their_font_bytes_are_collected()
    {
        //Arrange
        ulong[] handles = MakeAndForget();

        //Act
        for (int i = 0; i < 3; i++)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
        }

        //Assert - a font destroyed already is not a live handle any more
        foreach (ulong h in handles)
        {
            NativeMethods.cbhmd_destroy_font(0, h).Should().Be((int)VrStatus.InvalidHandle);
        }
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    private static ulong[] MakeAndForget() => NativeDrawingFonts.Of(CbdsFixtureTests.Fonts());
}
