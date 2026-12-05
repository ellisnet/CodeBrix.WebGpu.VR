using System;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>How a <see cref="RippleField"/>'s rings look and move. The defaults: speed 90, wavelength 16, rings 3, decay 1.8, height 1, no walls.</summary>
public sealed class RippleOptions
{
    /// <summary>Calibrated units per second the ring's front travels; above 0. 90.</summary>
    public float Speed { get; set; } = 90f;

    /// <summary>Crest to crest, calibrated units (times a drop's size); above 0. 16.</summary>
    public float Wavelength { get; set; } = 16f;

    /// <summary>How many crests are visible behind the front (the ring width is <c>rings x wavelength / 2</c>); above 0. 3.</summary>
    public float Rings { get; set; } = 3f;

    /// <summary>Seconds for a drop's rings to fall to 1/e; above 0. 1.8.</summary>
    public float Decay { get; set; } = 1.8f;

    /// <summary>The amplitude of a strength-1 drop, calibrated units; finite. 1.</summary>
    public float Height { get; set; } = 1f;

    /// <summary>The field's rectangle reflects rings (mirror images: one bounce off each wall and the corners). False.</summary>
    public bool Walls { get; set; }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public RippleOptions Clone() => (RippleOptions)MemberwiseClone();

    //Checks the options; the message names the option to change
    internal void Validate()
    {
        foreach ((string name, float value) in new[] { ("Speed", Speed), ("Wavelength", Wavelength), ("Rings", Rings), ("Decay", Decay) })
        {
            if (!(Single.IsFinite(value) && value > 0f))
            {
                throw new ArgumentException($"The ripple option {name} must be a finite number above 0 (it is {value}).");
            }
        }
        if (!Single.IsFinite(Height)) { throw new ArgumentException($"The ripple option Height must be a finite number (it is {Height})."); }
    }
}
