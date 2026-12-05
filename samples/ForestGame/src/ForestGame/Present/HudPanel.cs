using System;
using CodeBrix.WebGpu.VR;

namespace ForestGame.Present;

/// <summary>
/// One of the heads-up display's panels: it keeps what it last sent (placement, visibility), so
/// that an update that changes nothing sends nothing, and so that tests can read where it is.
/// </summary>
public sealed class HudPanel : IDisposable
{
    private readonly Panel _panel;
    private bool _hasContent;

    /// <summary>A panel at <paramref name="placement"/>, hidden until it has content.</summary>
    /// <param name="vr">The session.</param>
    /// <param name="placement">Where it is.</param>
    public HudPanel(VrSession vr, PanelPlacement placement)
    {
        _panel = vr.Panels.Create(placement);
        Placement = placement;
    }

    /// <summary>Where it is (as last sent).</summary>
    public PanelPlacement Placement { get; private set; }

    /// <summary>Whether it is shown (as last sent).</summary>
    public bool Visible { get; private set; } = true;

    /// <summary>The text shown, for text panels (null otherwise).</summary>
    public string Text { get; private set; }

    /// <summary>The picture's size in pixels.</summary>
    public (int Width, int Height) Pixels { get; private set; }

    /// <summary>Shown and with content: what a wearer would see.</summary>
    public bool Shown => Visible && _hasContent;

    /// <summary>Moves it (only when the placement changed).</summary>
    /// <param name="placement">Where.</param>
    public void Place(PanelPlacement placement)
    {
        if (!Same(placement, Placement))
        {
            _panel.Placement = placement;
            Placement = placement;
        }
    }

    /// <summary>Shows or hides it (only when that changed).</summary>
    /// <param name="visible">Whether shown.</param>
    public void Show(bool visible)
    {
        if (visible != Visible)
        {
            _panel.Visible = visible;
            Visible = visible;
        }
    }

    /// <summary>Its content becomes native text.</summary>
    /// <param name="content">The text.</param>
    /// <param name="measure">Its measures.</param>
    public void SetText(TextPanel content, TextMeasure measure)
    {
        _panel.SetText(content);
        Text = content.Text;
        Pixels = (measure.Width, measure.Height);
        _hasContent = true;
    }

    /// <summary>Its content becomes a picture.</summary>
    /// <param name="rgba">RGBA8 pixels, rows top first.</param>
    /// <param name="width">Width, pixels.</param>
    /// <param name="height">Height, pixels.</param>
    public void SetPixels(byte[] rgba, int width, int height)
    {
        _panel.SetPixels(rgba, width, height);
        Text = null;
        Pixels = (width, height);
        _hasContent = true;
    }

    /// <inheritdoc />
    public void Dispose() => _panel.Dispose();

    private static bool Same(PanelPlacement a, PanelPlacement b)
        => a.Anchor == b.Anchor && a.Pose.Position == b.Pose.Position && a.Pose.Orientation == b.Pose.Orientation && a.Size == b.Size && a.Layer == b.Layer;
}
