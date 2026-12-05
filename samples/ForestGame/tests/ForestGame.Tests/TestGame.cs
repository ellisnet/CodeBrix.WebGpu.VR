using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.SamsungOdyssey;
using ForestGame.App;
using ForestGame.Headless;
using ForestGame.Present;
using ForestGame.Rules.Present;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The game on headless sessions, for the tests.</summary>
internal static class TestGame
{
    private static readonly Lazy<string> AssetFolder = new Lazy<string>(GameAssets.FindFolder);

    /// <summary>The sample's asset folder (or a skip when it is missing).</summary>
    public static string Assets => AssetFolder.Value ?? throw new InvalidOperationException("the sample's assets folder was not found");

    /// <summary>A headless session without a GPU (synthetic optics).</summary>
    public static VrSession OpenLogic() => VrSession.OpenHeadless(new HeadlessOptions());

    /// <summary>A headless session with a GPU, or a skip.</summary>
    /// <param name="eye">The eye images' size a side (null: the profile's, at <paramref name="scale"/>).</param>
    /// <param name="scale">The render scale.</param>
    /// <returns>The session.</returns>
    public static VrSession OpenGpu(int? eye = 512, float scale = 1f)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, GpuTiming = true, EyeSize = eye is int e ? new Size(e, e) : null, RenderScale = scale, Base = new SessionOptions { MaxAnisotropy = 2 } }, SamsungOdysseyProfile.Load());
        }
        catch (VrException ex)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return null;
        }
    }

    /// <summary>The game on <paramref name="vr"/>, with placeholder boxes unless <paramref name="models"/>.</summary>
    /// <param name="vr">The session.</param>
    /// <param name="seed">The forest's seed.</param>
    /// <param name="startScore">Starting score.</param>
    /// <param name="temple">The temple (null: at random).</param>
    /// <param name="models">Load the models.</param>
    /// <param name="sounds">The sounds (null: silent).</param>
    /// <param name="lines">Where the game's lines go (null: nowhere).</param>
    /// <param name="winAt">The diagnostic win's time (null: none).</param>
    /// <returns>The game session.</returns>
    public static GameSession Create(VrSession vr, ulong seed = 1, uint startScore = 0, Temple? temple = null, bool models = false, ISounds sounds = null, List<string> lines = null, double? winAt = null)
    {
        var setup = new GameSetup { Seed = seed, StartScore = startScore, Temple = temple, Settings = new GameSettings(), Verbose = true, DiagnosticWinAt = winAt };
        return GameSession.Create(vr, new GameParts { Setup = setup, Assets = Assets, Placeholder = !models, Sounds = sounds, Say = lines == null ? null : lines.Add });
    }
}
