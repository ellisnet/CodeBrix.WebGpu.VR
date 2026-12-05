using System;
using System.Globalization;
using CodeBrix.WebGpu.VR;

namespace StereoPanels;

/// <summary>The command line.</summary>
internal sealed class Options
{
    /// <summary>What the program takes.</summary>
    public const string Usage =
        "usage: StereoPanels [--seconds N] [--separation X] [--pixels W] [--only mono|1|2|3] [--multiview auto|on|off] [--headless [--capture FOLDER]]\n"
        + "  --seconds N        run N seconds (0, the default: until Ctrl+C)\n"
        + "  --separation X     the separation as a multiple of the default (1; 0 flat; negative turns the depth round)\n"
        + "  --pixels W         the drawings' textures W pixels wide (the default 640; each redraw costs GPU time by its size)\n"
        + "  --only WHICH       show only one panel: mono, 1 (two pictures), 2 (a pair of drawings) or 3 (one drawing with depth)\n"
        + "  --multiview MODE   both eyes in one pass: auto (the default), on, off\n"
        + "  --headless         no headset: simulated frames on the GPU (with --capture FOLDER: both eyes saved as a PNG)";

    /// <summary>Seconds to run (0: until stopped).</summary>
    public double Seconds { get; private set; }

    /// <summary>The separation as a multiple of the default.</summary>
    public float SeparationScale { get; private set; } = 1f;

    /// <summary>Whether both eyes are drawn in one pass.</summary>
    public MultiviewMode Multiview { get; private set; } = MultiviewMode.Auto;

    /// <summary>The drawings' texture width, pixels.</summary>
    public int PixelWidth { get; private set; } = 640;

    /// <summary>Only this panel (null: all four).</summary>
    public string Only { get; private set; }

    /// <summary>Without a headset.</summary>
    public bool Headless { get; private set; }

    /// <summary>Where the headless run saves its picture (null: nowhere).</summary>
    public string Capture { get; private set; }

    /// <summary>Only print the usage.</summary>
    public bool Help { get; private set; }

    /// <summary>Reads the command line.</summary>
    /// <exception cref="ArgumentException">Something is not understood.</exception>
    public static Options Parse(string[] args)
    {
        var o = new Options();
        for (int i = 0; i < args.Length; i++)
        {
            string Value() => i + 1 < args.Length ? args[++i] : throw new ArgumentException(args[i] + " needs a value");
            switch (args[i])
            {
                case "--seconds":
                    o.Seconds = double.Parse(Value(), CultureInfo.InvariantCulture);
                    break;
                case "--separation":
                    o.SeparationScale = float.Parse(Value(), CultureInfo.InvariantCulture);
                    if (!float.IsFinite(o.SeparationScale)) { throw new ArgumentException("--separation needs a number"); }
                    break;
                case "--multiview":
                    o.Multiview = Value() switch
                    {
                        "auto" => MultiviewMode.Auto,
                        "on" => MultiviewMode.On,
                        "off" => MultiviewMode.Off,
                        string v => throw new ArgumentException("--multiview is auto, on or off (not " + v + ")"),
                    };
                    break;
                case "--pixels":
                    o.PixelWidth = int.Parse(Value(), CultureInfo.InvariantCulture);
                    if (o.PixelWidth < 64 || o.PixelWidth > 4096) { throw new ArgumentException("--pixels is 64 to 4096"); }
                    break;
                case "--only":
                    o.Only = Value();
                    if (o.Only is not ("mono" or "1" or "2" or "3")) { throw new ArgumentException("--only is mono, 1, 2 or 3"); }
                    break;
                case "--headless":
                    o.Headless = true;
                    break;
                case "--capture":
                    o.Capture = Value();
                    break;
                case "--help":
                case "-h":
                    o.Help = true;
                    break;
                default:
                    throw new ArgumentException("not understood: " + args[i]);
            }
        }
        if (o.Headless && o.Seconds <= 0) { o.Seconds = 2; }
        return o;
    }
}
