using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;

namespace ForestGame.Present;

/// <summary>
/// A group of boxes that is redrawn as a whole (an animal, the Avian, a marker): its instances
/// are kept and moved; surplus ones are hidden.
/// </summary>
public sealed class BoxSet
{
    private readonly BoxPainter _painter;
    private readonly List<(MeshInstance Instance, Vector3 Colour, bool Unlit, bool Shown)> _boxes = new List<(MeshInstance, Vector3, bool, bool)>();

    /// <summary>An empty group.</summary>
    /// <param name="painter">The painter.</param>
    public BoxSet(BoxPainter painter)
    {
        _painter = painter;
    }

    /// <summary>Shows exactly <paramref name="boxes"/>.</summary>
    /// <param name="boxes">The boxes.</param>
    public void Set(List<BoxShape> boxes)
    {
        for (int i = 0; i < boxes.Count; i++)
        {
            BoxShape b = boxes[i];
            if (i == _boxes.Count)
            {
                _boxes.Add((_painter.Create(b), b.Colour, b.Unlit, true));
                continue;
            }
            (MeshInstance instance, Vector3 colour, bool unlit, bool shown) = _boxes[i];
            instance.World = b.World;
            if (colour != b.Colour || unlit != b.Unlit)
            {
                instance.Material = _painter.Material(b.Colour, b.Unlit);
            }
            if (!shown)
            {
                instance.Visible = true;
            }
            _boxes[i] = (instance, b.Colour, b.Unlit, true);
        }
        for (int i = boxes.Count; i < _boxes.Count; i++)
        {
            if (_boxes[i].Shown)
            {
                _boxes[i].Instance.Visible = false;
                _boxes[i] = (_boxes[i].Instance, _boxes[i].Colour, _boxes[i].Unlit, false);
            }
        }
    }

    /// <summary>Hides every box.</summary>
    public void Hide() => Set(new List<BoxShape>());

    /// <summary>Removes every box from the scene.</summary>
    public void Dispose()
    {
        foreach ((MeshInstance instance, _, _, _) in _boxes)
        {
            instance.Dispose();
        }
        _boxes.Clear();
    }
}
