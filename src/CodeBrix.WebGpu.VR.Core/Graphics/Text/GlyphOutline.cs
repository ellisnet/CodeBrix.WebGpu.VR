using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// A glyph's outline in FONT UNITS (y up; the origin is the glyph's origin on the baseline) and the box around its
/// points (<see cref="Font.GetGlyphOutline" />, or <see cref="FromCommands" /> for an outline of the caller's own). A
/// glyph without ink (a space) has no commands and no bounds. Immutable.
/// </summary>
public sealed class GlyphOutline
{
    private GlyphOutline(OutlineCommand[] commands, OutlineBounds? bounds)
    {
        Commands = commands;
        Bounds = bounds;
    }

    /// <summary>An outline without ink.</summary>
    public static GlyphOutline Empty { get; } = new GlyphOutline(Array.Empty<OutlineCommand>(), null);

    /// <summary>The drawing commands, contour by contour.</summary>
    public IReadOnlyList<OutlineCommand> Commands { get; }

    /// <summary>The box around every point (control points included); null when there is no ink.</summary>
    public OutlineBounds? Bounds { get; }

    /// <summary>An outline from commands (copied), with its bounds worked out.</summary>
    /// <param name="commands">The commands, in font units, y up.</param>
    /// <returns>The outline.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="commands" /> is null.</exception>
    public static GlyphOutline FromCommands(IEnumerable<OutlineCommand> commands)
    {
        ArgumentNullException.ThrowIfNull(commands);
        OutlineCommand[] copy = commands.ToArray();
        return new GlyphOutline(copy, BoundsOf(copy));
    }

    /// <summary>The box around the points of a list of commands (control points included); null when there is none.</summary>
    /// <param name="commands">The commands.</param>
    /// <returns>The bounds, or null.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="commands" /> is null.</exception>
    public static OutlineBounds? BoundsOf(IEnumerable<OutlineCommand> commands)
    {
        ArgumentNullException.ThrowIfNull(commands);
        bool any = false;
        Vector2 min = Vector2.Zero;
        Vector2 max = Vector2.Zero;
        void Add(Vector2 point)
        {
            if (!any)
            {
                min = point;
                max = point;
                any = true;
                return;
            }

            min = Vector2.Min(min, point);
            max = Vector2.Max(max, point);
        }

        foreach (OutlineCommand command in commands)
        {
            switch (command.Kind)
            {
                case OutlineCommandKind.MoveTo:
                case OutlineCommandKind.LineTo:
                    Add(command.Point);
                    break;
                case OutlineCommandKind.QuadTo:
                    Add(command.Control1);
                    Add(command.Point);
                    break;
                case OutlineCommandKind.CurveTo:
                    Add(command.Control1);
                    Add(command.Control2);
                    Add(command.Point);
                    break;
            }
        }

        return any ? new OutlineBounds(min.X, min.Y, max.X, max.Y) : null;
    }
}
