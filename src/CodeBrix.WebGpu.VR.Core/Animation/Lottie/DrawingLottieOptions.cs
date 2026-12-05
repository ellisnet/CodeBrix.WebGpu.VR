using System;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>How a Lottie document is read (<see cref="DrawingLottie.FromJson"/>, the <c>Load</c> methods).</summary>
public sealed class DrawingLottieOptions
{
    private int _maxRepeaterCopies = 1000;

    /// <summary>
    /// The most copies one repeater may make; 1000 by default. A document asking for more is
    /// limited to this and reported (<see cref="DrawingLottieWarningKind.RepeaterCopiesLimited"/>).
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set below 0.</exception>
    public int MaxRepeaterCopies
    {
        get => _maxRepeaterCopies;
        set
        {
            if (value < 0) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _maxRepeaterCopies = value;
        }
    }

    /// <summary>
    /// Draws solid-colour layers ("ty" 1) as a filled rectangle of their size and colour; <c>true</c>
    /// by default. Off, they are not drawn and are reported.
    /// </summary>
    public bool DrawSolidLayers { get; set; } = true;
}
