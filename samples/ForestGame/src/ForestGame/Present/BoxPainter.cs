using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;

namespace ForestGame.Present;

/// <summary>
/// Boxes in the VR library's scene: one shared unit cube and one material per colour, a mesh
/// instance per box. Used for the placeholder world and for the highlight markers.
/// </summary>
public sealed class BoxPainter
{
    private readonly VrSession _vr;
    private readonly Dictionary<(Vector3, bool), LitMaterial> _materials = new Dictionary<(Vector3, bool), LitMaterial>();
    private Mesh _cube;

    /// <summary>A painter for the session's scene.</summary>
    /// <param name="vr">The session.</param>
    public BoxPainter(VrSession vr)
    {
        _vr = vr;
    }

    /// <summary>Mesh instances made so far (for the summary).</summary>
    public int InstancesMade { get; private set; }

    /// <summary>The material of a colour (made on first use).</summary>
    /// <param name="colour">Linear colour.</param>
    /// <param name="unlit">Unlit.</param>
    /// <returns>The material.</returns>
    public LitMaterial Material(Vector3 colour, bool unlit)
    {
        if (!_materials.TryGetValue((colour, unlit), out LitMaterial m))
        {
            m = _vr.Graphics.CreateMaterial(new Color4(colour.X, colour.Y, colour.Z));
            m.SpecularStrength = 0f;
            m.Unlit = unlit;
            _materials[(colour, unlit)] = m;
        }
        return m;
    }

    /// <summary>A new box in the scene.</summary>
    /// <param name="box">The box.</param>
    /// <returns>Its instance.</returns>
    public MeshInstance Create(in BoxShape box)
    {
        _cube ??= _vr.Graphics.CreateMesh(MeshShapes.Cube(1f), "box");
        InstancesMade++;
        return _vr.Scene.CreateMeshInstance(_cube, Material(box.Colour, box.Unlit), box.World);
    }
}
