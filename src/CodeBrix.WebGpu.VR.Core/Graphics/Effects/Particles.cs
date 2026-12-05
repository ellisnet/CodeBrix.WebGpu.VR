using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>What kind of shape an <see cref="EmitterShape" /> is.</summary>
public enum EmitterShapeKind
{
    /// <summary>At the emitter's position.</summary>
    Point = 0,

    /// <summary>Anywhere in a ball around the position (evenly in volume).</summary>
    Sphere = 1,

    /// <summary>Anywhere in a box around the position, aligned with the scene's axes.</summary>
    Box = 2,

    /// <summary>On a disc around the position, facing the emitter's direction, moving within the cone's angle.</summary>
    Cone = 3,
}

/// <summary>Where an emitter starts its particles: <see cref="Point" /> (also <c>default</c>), <see cref="Sphere" />, <see cref="Box" /> or <see cref="Cone" />.</summary>
public readonly record struct EmitterShape
{
    private EmitterShape(EmitterShapeKind kind, float radius, Vector3 halfExtents, float angle)
    {
        Kind = kind;
        Radius = radius;
        HalfExtents = halfExtents;
        Angle = angle;
    }

    /// <summary>At the emitter's position.</summary>
    public static EmitterShape Point => default;

    /// <summary>The kind of shape.</summary>
    public EmitterShapeKind Kind { get; }

    /// <summary>The sphere's radius, or the cone's base-disc radius (0: a point), in scene units.</summary>
    public float Radius { get; }

    /// <summary>Half the box's size on each axis, in scene units.</summary>
    public Vector3 HalfExtents { get; }

    /// <summary>The cone's half-angle in radians (the emitter's spread is not used for a cone).</summary>
    public float Angle { get; }

    /// <summary>Anywhere in a ball of <paramref name="radius" /> around the position (evenly in volume).</summary>
    /// <param name="radius">The radius in scene units.</param>
    /// <returns>The shape.</returns>
    public static EmitterShape Sphere(float radius) => new EmitterShape(EmitterShapeKind.Sphere, radius, Vector3.Zero, 0f);

    /// <summary>Anywhere in a box around the position, aligned with the scene's axes.</summary>
    /// <param name="halfExtents">Half the box's size on each axis.</param>
    /// <returns>The shape.</returns>
    public static EmitterShape Box(Vector3 halfExtents) => new EmitterShape(EmitterShapeKind.Box, 0f, halfExtents, 0f);

    /// <summary>On a disc of <paramref name="radius" /> around the position, facing the emitter's direction, and moving within <paramref name="angle" /> of it (the emitter's spread is not used).</summary>
    /// <param name="radius">The base disc's radius (0: a point).</param>
    /// <param name="angle">The half-angle in radians.</param>
    /// <returns>The shape.</returns>
    public static EmitterShape Cone(float radius, float angle) => new EmitterShape(EmitterShapeKind.Cone, radius, Vector3.Zero, angle);
}

/// <summary>
/// An emitter of a <see cref="ParticleSystem" />: where, how many and how fast. It may move every frame: a changed emitter
/// is sent when it is given to the system (<see cref="ParticleSystem.Emitter" />, <see cref="ParticleSystem.AddEmitter" />)
/// or when <see cref="ParticleSystem.Commit" /> is called; particles of a moving emitter start along its path through the
/// native step, not in clumps.
/// </summary>
public sealed class ParticleEmitter
{
    /// <summary>The shape particles start in. Default <see cref="EmitterShape.Point" />.</summary>
    public EmitterShape Shape { get; set; } = EmitterShape.Point;

    /// <summary>The centre, in scene units.</summary>
    public Vector3 Position { get; set; }

    /// <summary>The main direction particles move in (normalised for use; zero means +Y). Default +Y.</summary>
    public Vector3 Direction { get; set; } = Vector3.UnitY;

    /// <summary>How far starting directions may stray from <see cref="Direction" />, in radians (0: all along it; pi: every direction). Default 0.3.</summary>
    public float Spread { get; set; } = 0.3f;

    /// <summary>Particles per second (0: only bursts). Default 50.</summary>
    public float Rate { get; set; } = 50f;

    /// <summary>The slowest starting speed, in scene units per second. Default 1.</summary>
    public float SpeedMin { get; set; } = 1f;

    /// <summary>The fastest starting speed. Default 2.</summary>
    public float SpeedMax { get; set; } = 2f;

    /// <summary>The shortest life in seconds. Default 1.</summary>
    public float LifetimeMin { get; set; } = 1f;

    /// <summary>The longest life in seconds. Default 2.</summary>
    public float LifetimeMax { get; set; } = 2f;

    /// <summary>The direction as the step uses it: unit length, +Y for a zero vector.</summary>
    internal Vector3 Axis
    {
        get
        {
            float length = Direction.Length();
            return length > 1e-12f && float.IsFinite(length) ? Direction / length : Vector3.UnitY;
        }
    }

    /// <summary>
    /// Places the emitter by a world transform - for example a model node's (<see cref="ModelInstance.GetNodeWorldMatrix(int)" />),
    /// so the emitter follows the node: the position is the transform's translation and the direction its +Y axis.
    /// </summary>
    /// <param name="world">The transform.</param>
    public void Place(Matrix4x4 world)
    {
        Position = world.Translation;
        Vector3 direction = Vector3.TransformNormal(Vector3.UnitY, world);
        if (direction.LengthSquared() > 0f) Direction = Vector3.Normalize(direction);
    }

    /// <summary>A copy of the emitter.</summary>
    /// <returns>The copy.</returns>
    public ParticleEmitter Clone() => (ParticleEmitter)MemberwiseClone();
}

/// <summary>How particles move and look over their life (sent when given to <see cref="ParticleSystem.Settings" /> or at <see cref="ParticleSystem.Commit" />).</summary>
public sealed class ParticleSettings
{
    /// <summary>A constant acceleration in scene units per second squared (gravity, a draught). Default zero.</summary>
    public Vector3 Acceleration { get; set; }

    /// <summary>Air drag: the velocity falls by <c>exp(-Drag * dt)</c> each step (0: none). Default 0.</summary>
    public float Drag { get; set; }

    /// <summary>The size (width, in scene units) at birth. Default 0.2.</summary>
    public float SizeAtBirth { get; set; } = 0.2f;

    /// <summary>The size at death. Default 0.05.</summary>
    public float SizeAtDeath { get; set; } = 0.05f;

    /// <summary>The linear colour at birth. Default warm white (1, 0.9, 0.7).</summary>
    public Vector3 ColorAtBirth { get; set; } = new Vector3(1f, 0.9f, 0.7f);

    /// <summary>The linear colour at death. Default orange-red (1, 0.3, 0.05).</summary>
    public Vector3 ColorAtDeath { get; set; } = new Vector3(1f, 0.3f, 0.05f);

    /// <summary>The opacity at birth, 0..1. Default 1.</summary>
    public float OpacityAtBirth { get; set; } = 1f;

    /// <summary>The opacity at death, 0..1. Default 1.</summary>
    public float OpacityAtDeath { get; set; } = 1f;

    /// <summary>Multiplies the colour; above 1 on the HDR path makes particles bloom. Default 1.</summary>
    public float Intensity { get; set; } = 1f;

    /// <summary>The last part of the life (0..1) over which a particle fades out smoothly. Default 0.3.</summary>
    public float FadeOut { get; set; } = 0.3f;
}

/// <summary>
/// VELOCITY-STRETCHED SPRITES (<see cref="ParticleSystem.Stretch" />, off by default): each particle is drawn longer along
/// its motion as seen by each eye - sparks become streaks, rain becomes lines - and keeps its width. The length is the
/// size plus the distance the particle moves across the screen in <see cref="Factor" /> seconds, never more than
/// <see cref="Max" /> sizes; a particle standing still, or coming straight at the eye, stays round. The texture's
/// horizontal runs along the motion.
/// </summary>
/// <param name="Factor">The seconds of motion the sprite spans (0: no stretch). Default 0.05.</param>
/// <param name="Max">The longest a sprite gets, in sizes (at least 1). Default 4.</param>
public readonly record struct ParticleStretch(float Factor, float Max)
{
    /// <summary>The default stretch: 0.05 seconds of motion, at most 4 sizes.</summary>
    public ParticleStretch()
        : this(0.05f, 4f)
    {
    }

    /// <summary>The shader's terms: the factor at least 0, the longest length at least 1 size (so a longest length above 0 means "on").</summary>
    internal Vector2 ShaderTerms => new Vector2(float.IsFinite(Factor) ? MathF.Max(Factor, 0f) : 0f, float.IsFinite(Max) ? MathF.Max(Max, 1f) : 1f);
}

/// <summary>The settings fixed when a <see cref="ParticleSystem" /> is made.</summary>
public sealed class ParticleSystemOptions
{
    /// <summary>The most particles alive at once (1 to <see cref="ParticleSystem.MaxCapacity" />). When more are emitted, the OLDEST emitted are replaced. Default 1024.</summary>
    public int Capacity { get; set; } = 1024;

    /// <summary>The seed of the GPU's random numbers: the same seed and the same sequence of steps (and of emitter settings and bursts) give the same particles. Default 1.</summary>
    public uint Seed { get; set; } = 1;

    /// <summary>Additive (order-independent; the default) or ordinary transparency (NOT sorted).</summary>
    public GlowBlend Blend { get; set; } = GlowBlend.Additive;

    /// <summary>The longest step in seconds: a longer frame is simulated as this much. Default 0.1.</summary>
    public float MaxStep { get; set; } = 0.1f;

    /// <summary>The label of the system's buffers, or null.</summary>
    public string Label { get; set; }
}
