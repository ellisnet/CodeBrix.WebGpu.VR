using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>What <see cref="Scene.RayCast"/> tests a ray against.</summary>
[Flags]
public enum RayTargets
{
    /// <summary>Nothing.</summary>
    None = 0,

    /// <summary>Panels, by their rectangles (the hit names the pixel).</summary>
    Panels = 1,

    /// <summary>Model instances, mesh instances and levels of detail, by their world culling BOUNDS (boxes, not triangles).</summary>
    Instances = 2,
}

/// <summary>The nearest thing a ray hit (<see cref="Scene.RayCast"/>): a <see cref="PanelHit"/> or an <see cref="InstanceHit"/>.</summary>
public abstract class RayHit
{
    private protected RayHit(Vector3 point, float distance)
    {
        Point = point;
        Distance = distance;
    }

    /// <summary>Where the ray hit, world space.</summary>
    public Vector3 Point { get; }

    /// <summary>The distance from the ray's origin to <see cref="Point"/>, metres.</summary>
    public float Distance { get; }
}

/// <summary>A ray hit on a panel.</summary>
public sealed class PanelHit : RayHit
{
    internal PanelHit(Panel panel, Vector2 pixel, Vector3 point, float distance)
        : base(point, distance)
    {
        Panel = panel;
        Pixel = pixel;
    }

    /// <summary>The panel hit (null when this process no longer holds it).</summary>
    public Panel Panel { get; }

    /// <summary>The pixel of the panel's content hit, from its top-left corner (fractional).</summary>
    public Vector2 Pixel { get; }
}

/// <summary>
/// A ray hit on an instance's bounds: a <see cref="ModelInstance"/> (a level of detail reports its first level's
/// instance) or a <see cref="MeshInstance"/>.
/// </summary>
public sealed class InstanceHit : RayHit
{
    internal InstanceHit(GraphicsResource instance, Vector3 point, float distance)
        : base(point, distance)
    {
        Instance = instance;
    }

    /// <summary>The instance hit: a <see cref="ModelInstance"/> or a <see cref="MeshInstance"/> (null when it is no longer alive).</summary>
    public GraphicsResource Instance { get; }

    /// <summary>The model instance hit, or null when the hit is a mesh instance.</summary>
    public ModelInstance ModelInstance => Instance as ModelInstance;

    /// <summary>The mesh instance hit, or null when the hit is a model instance.</summary>
    public MeshInstance MeshInstance => Instance as MeshInstance;
}
