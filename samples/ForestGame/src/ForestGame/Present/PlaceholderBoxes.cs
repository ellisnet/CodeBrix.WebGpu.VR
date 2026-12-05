using System;
using System.Collections.Generic;
using System.Numerics;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>A coloured box: its centre, rotation and size (metres), linear colour, and whether it is lit.</summary>
/// <param name="Center">Its centre, world.</param>
/// <param name="Rotation">Its rotation.</param>
/// <param name="Size">Its edge lengths along its own axes.</param>
/// <param name="Colour">Its colour (linear RGB).</param>
/// <param name="Unlit">Drawn in its colour whatever the light (markers).</param>
public readonly record struct BoxShape(Vector3 Center, Quaternion Rotation, Vector3 Size, Vector3 Colour, bool Unlit = false)
{
    /// <summary>The box's world matrix for a unit cube.</summary>
    public Matrix4x4 World => Matrix4x4.CreateScale(Size) * Matrix4x4.CreateFromQuaternion(Rotation) * Matrix4x4.CreateTranslation(Center);
}

/// <summary>
/// The placeholder world as boxes, as the Rust game's placeholder visuals draw it: trees as
/// tall trunks with green tiers or crowns, floor details, a temple as a hall of columns, the
/// animals at their real sizes in their species' colours, the Avian with two flapping wings, and
/// the highlight markers (a ring on the ground and a turning diamond above an animal).
/// </summary>
public static class PlaceholderBoxes
{
    private static Quaternion RotY(float a) => Quaternion.CreateFromAxisAngle(Vector3.UnitY, a);

    private static Quaternion RotX(float a) => Quaternion.CreateFromAxisAngle(Vector3.UnitX, a);

    private static Quaternion RotZ(float a) => Quaternion.CreateFromAxisAngle(Vector3.UnitZ, a);

    private static BoxShape Yawed(Vector3 c, float yaw, Vector3 size, Vector3 colour) => new BoxShape(c, RotY(yaw), size, colour);

    /// <summary>The boxes of a tree.</summary>
    /// <param name="kind">Its kind.</param>
    /// <param name="b">Its base, world.</param>
    /// <param name="height">Its height.</param>
    /// <param name="trunk">Its trunk radius.</param>
    /// <param name="yaw">Its turn about the vertical.</param>
    /// <param name="o">Where the boxes go.</param>
    public static void Tree(TreeKind kind, Vector3 b, float height, float trunk, float yaw, List<BoxShape> o)
    {
        (Vector3 bark, Vector3 leaves, int tiers, float crownFrom) = kind switch
        {
            TreeKind.DouglasFir => (new Vector3(0.33f, 0.22f, 0.14f), new Vector3(0.1f, 0.27f, 0.13f), 5, 0.25f),
            TreeKind.RedCedar => (new Vector3(0.45f, 0.22f, 0.12f), new Vector3(0.18f, 0.36f, 0.16f), 4, 0.18f),
            TreeKind.BigleafMaple => (new Vector3(0.36f, 0.3f, 0.22f), new Vector3(0.3f, 0.48f, 0.14f), 0, 0.45f),
            _ => (new Vector3(0.68f, 0.68f, 0.62f), new Vector3(0.33f, 0.5f, 0.22f), 0, 0.5f),
        };
        float w = trunk * 2f;
        float trunkH = tiers > 0 ? height * 0.95f : height * 0.6f;
        o.Add(Yawed(b + Vector3.UnitY * (trunkH * 0.5f), yaw, new Vector3(w, trunkH, w), bark));
        if (tiers > 0)
        {
            float span = height * (1f - crownFrom);
            float baseWidth = kind == TreeKind.RedCedar ? height * 0.26f : height * 0.2f;
            for (int i = 0; i < tiers; i++)
            {
                float f = i / (float)tiers;
                float width = baseWidth * (1f - f * 0.8f);
                float tierH = span / tiers * 1.15f;
                float y = height * crownFrom + span * f + tierH * 0.5f;
                float shade = 1f - 0.08f * (i % 2);
                o.Add(Yawed(b + Vector3.UnitY * y, yaw + i * 0.45f, new Vector3(width, tierH, width), leaves * shade));
            }
        }
        else
        {
            float crown = height * 0.45f;
            o.Add(Yawed(b + Vector3.UnitY * (height * 0.72f), yaw, new Vector3(crown, height * 0.45f, crown * 0.9f), leaves));
            o.Add(Yawed(b + new Vector3(crown * 0.25f, height * 0.86f, -crown * 0.15f), yaw + 0.6f, new Vector3(crown * 0.6f), leaves * 0.88f));
        }
    }

    /// <summary>The boxes of the forest (trees and floor details).</summary>
    /// <param name="forest">The forest.</param>
    /// <returns>The boxes.</returns>
    public static List<BoxShape> Forest(Forest forest)
    {
        var o = new List<BoxShape>();
        foreach (Tree t in forest.Trees)
        {
            Tree(t.Kind, t.Position, t.Height, t.TrunkRadius, t.Yaw, o);
        }
        foreach (Detail d in forest.Details)
        {
            Vector3 p = d.Position;
            switch (d.Kind)
            {
                case DetailKind.Boulder:
                    Vector3 grey = new Vector3(0.46f, 0.47f, 0.45f) * (0.9f + 0.08f * d.Variant);
                    o.Add(Yawed(p + Vector3.UnitY * (d.Size * 0.4f), d.Yaw, new Vector3(d.Size * 1.8f, d.Size * 0.9f, d.Size * 1.5f), grey));
                    o.Add(Yawed(p + new Vector3(d.Size * 0.3f, d.Size * 0.75f, 0f), d.Yaw + 0.7f, new Vector3(d.Size * 0.9f), grey * 1.1f));
                    break;
                case DetailKind.Log:
                    o.Add(Yawed(p + Vector3.UnitY * 0.3f, d.Yaw, new Vector3(d.Size * 2f, 0.6f, 0.6f), new Vector3(0.38f, 0.27f, 0.17f)));
                    o.Add(Yawed(p + Vector3.UnitY * 0.58f, d.Yaw, new Vector3(d.Size * 1.6f, 0.06f, 0.4f), new Vector3(0.3f, 0.42f, 0.18f)));
                    break;
                case DetailKind.Stump:
                    o.Add(Yawed(p + Vector3.UnitY * 0.25f, d.Yaw, new Vector3(d.Size * 2f, 0.5f, d.Size * 2f), new Vector3(0.4f, 0.3f, 0.2f)));
                    o.Add(Yawed(p + Vector3.UnitY * 0.505f, d.Yaw, new Vector3(d.Size * 1.7f, 0.02f, d.Size * 1.7f), new Vector3(0.72f, 0.6f, 0.42f)));
                    break;
                default:
                    var green = new Vector3(0.16f, 0.42f + 0.05f * d.Variant, 0.14f);
                    for (int k = 0; k < 3; k++)
                    {
                        float a = d.Yaw + k * 1.05f;
                        o.Add(new BoxShape(p + Vector3.UnitY * (d.Size * 0.25f), RotY(a) * RotX(0.35f), new Vector3(0.08f, 0.04f, d.Size * 2.2f), green));
                    }
                    break;
            }
        }
        return o;
    }

    /// <summary>The boxes of a temple's placeholder hall, centred at the origin.</summary>
    /// <param name="temple">The temple.</param>
    /// <returns>The boxes.</returns>
    public static List<BoxShape> Temple(Temple temple)
    {
        (Vector3 main, Vector3 accent) = SceneEnvironment.TempleColours(temple);
        var stone = new Vector3(0.82f, 0.8f, 0.76f);
        var o = new List<BoxShape>();
        (float Half, float H)[] steps = { (17f, 0.2f), (16f, 0.4f), (15f, 0.6f) };
        for (int k = 0; k < steps.Length; k++)
        {
            (float half, float h) = steps[k];
            o.Add(new BoxShape(Vector3.UnitY * (h * 0.5f), Quaternion.Identity, new Vector3(half * 2f, h, half * 2f), k == 2 ? main * 0.6f + new Vector3(0.3f) : stone));
        }
        foreach ((float radius, int count, float height, Vector3 colour) in new[] { (12f, 16, 9f, main), (6f, 8, 12f, accent) })
        {
            for (int i = 0; i < count; i++)
            {
                float a = i / (float)count * MathF.Tau;
                var p = new Vector3(MathF.Cos(a) * radius, 0.6f, MathF.Sin(a) * radius);
                o.Add(new BoxShape(p + Vector3.UnitY * (height * 0.5f), RotY(a), new Vector3(0.9f, height, 0.9f), colour));
                o.Add(new BoxShape(p + Vector3.UnitY * (height + 0.2f), RotY(a), new Vector3(1.4f, 0.4f, 1.4f), stone));
            }
        }
        foreach ((float radius, float y, Vector3 colour) in new[] { (12f, 9.8f, accent), (6f, 12.8f, main) })
        {
            for (int i = 0; i < 24; i++)
            {
                float a = (i + 0.5f) / 24f * MathF.Tau;
                float len = radius * MathF.Tau / 24f + 0.3f;
                o.Add(new BoxShape(new Vector3(MathF.Cos(a) * radius, y, MathF.Sin(a) * radius), RotY(-a), new Vector3(0.8f, 0.8f, len), colour));
            }
        }
        o.Add(new BoxShape(Vector3.UnitY * 1.6f, RotY(0.785f), new Vector3(3f, 2f, 3f), accent));
        o.Add(new BoxShape(Vector3.UnitY * 3.2f, RotY(0.785f), new Vector3(1.2f), Vector3.Min(main * 1.2f, Vector3.One), true));
        return o;
    }

    private static (Vector3 Main, Vector3 Accent) SpeciesColours(Species s) => s switch
    {
        Species.Bunny => (new Vector3(0.86f, 0.84f, 0.78f), new Vector3(0.95f, 0.72f, 0.75f)),
        Species.Beaver => (new Vector3(0.38f, 0.23f, 0.12f), new Vector3(0.14f, 0.1f, 0.08f)),
        Species.Raccoon => (new Vector3(0.52f, 0.52f, 0.54f), new Vector3(0.06f, 0.06f, 0.06f)),
        Species.Fox => (new Vector3(0.95f, 0.45f, 0.1f), new Vector3(0.97f, 0.97f, 0.95f)),
        _ => (new Vector3(0.62f, 0.45f, 0.28f), new Vector3(0.95f, 0.93f, 0.88f)),
    };

    /// <summary>The boxes of an animal standing at <paramref name="p"/> facing <paramref name="heading"/>.</summary>
    /// <param name="s">Its species.</param>
    /// <param name="variant">Its look (deer: 1 has antlers).</param>
    /// <param name="p">Its feet, world.</param>
    /// <param name="heading">Its heading.</param>
    /// <param name="animation">How it moves.</param>
    /// <param name="time">Seconds since the start (breathing).</param>
    /// <param name="o">Where the boxes go.</param>
    public static void Animal(Species s, uint variant, Vector3 p, float heading, Animation animation, float time, List<BoxShape> o)
    {
        float l = s.Length();
        float h = s.Height();
        float w = s.Width();
        (Vector3 main, Vector3 accent) = SpeciesColours(s);
        Quaternion q = RotY(heading);
        Vector3 At(Vector3 local) => p + Vector3.Transform(local, q);
        float legH = h * 0.42f;
        float swing = animation.Kind == AnimationKind.Walk ? MathF.Sin(animation.Phase * MathF.Tau) * l * 0.08f : 0f;
        float breathe = 1f + 0.02f * MathF.Sin(time * 2f + variant);
        float bodyY = legH + (h - legH) * 0.5f;
        o.Add(new BoxShape(At(new Vector3(0f, bodyY, 0f)), q, new Vector3(w, (h - legH) * breathe, l * 0.68f), main));
        var head = new Vector3(0f, h * 0.92f, -l * 0.42f);
        o.Add(new BoxShape(At(head), q, new Vector3(w * 0.75f, h * 0.42f, l * 0.24f), main));
        (float X, float Z)[] legs = { (-1f, -1f), (1f, -1f), (-1f, 1f), (1f, 1f) };
        for (int i = 0; i < legs.Length; i++)
        {
            float sway = i == 0 || i == 3 ? swing : -swing;
            Vector3 legColour = s == Species.Fox ? new Vector3(0.15f, 0.1f, 0.08f) : main * 0.8f;
            o.Add(new BoxShape(At(new Vector3(legs[i].X * w * 0.3f, legH * 0.5f, legs[i].Z * l * 0.24f + sway)), q, new Vector3(w * 0.2f, legH, w * 0.2f), legColour));
        }
        switch (s)
        {
            case Species.Bunny:
                foreach (float x in new[] { -1f, 1f })
                {
                    o.Add(new BoxShape(At(head + new Vector3(x * w * 0.18f, h * 0.38f, l * 0.04f)), q, new Vector3(0.035f, h * 0.55f, 0.05f), main));
                    o.Add(new BoxShape(At(head + new Vector3(x * w * 0.18f, h * 0.38f, l * 0.01f)), q, new Vector3(0.02f, h * 0.42f, 0.03f), accent));
                }
                o.Add(new BoxShape(At(new Vector3(0f, bodyY + h * 0.1f, l * 0.36f)), q, new Vector3(0.07f), Vector3.One));
                break;
            case Species.Beaver:
                o.Add(new BoxShape(At(new Vector3(0f, h * 0.12f, l * 0.52f)), q, new Vector3(w * 0.7f, 0.04f, l * 0.32f), accent));
                break;
            case Species.Raccoon:
                o.Add(new BoxShape(At(head + new Vector3(0f, h * 0.05f, -l * 0.02f)), q, new Vector3(w * 0.8f, h * 0.12f, l * 0.2f), accent));
                for (int k = 0; k < 5; k++)
                {
                    o.Add(new BoxShape(At(new Vector3(0f, bodyY, l * (0.38f + 0.07f * k))), q, new Vector3(w * 0.32f, w * 0.32f, l * 0.075f), k % 2 == 0 ? main : accent));
                }
                break;
            case Species.Fox:
                foreach (float x in new[] { -1f, 1f })
                {
                    o.Add(new BoxShape(At(head + new Vector3(x * w * 0.22f, h * 0.25f, 0f)), q, new Vector3(0.05f, h * 0.2f, 0.04f), main));
                }
                o.Add(new BoxShape(At(new Vector3(0f, bodyY, l * 0.5f)), q, new Vector3(w * 0.45f, w * 0.45f, l * 0.3f), main));
                o.Add(new BoxShape(At(new Vector3(0f, bodyY, l * 0.68f)), q, new Vector3(w * 0.4f, w * 0.4f, l * 0.08f), accent));
                break;
            default:
                o.Add(new BoxShape(At(new Vector3(0f, h * 1.05f, -l * 0.36f)), q, new Vector3(w * 0.45f, h * 0.45f, w * 0.45f), main));
                var deerHead = new Vector3(0f, h * 1.32f, -l * 0.46f);
                o.Add(new BoxShape(At(deerHead), q, new Vector3(w * 0.6f, h * 0.24f, l * 0.22f), main));
                o.Add(new BoxShape(At(new Vector3(0f, bodyY + h * 0.15f, l * 0.36f)), q, new Vector3(0.12f, 0.14f, 0.06f), accent));
                if (variant == 1)
                {
                    foreach (float x in new[] { -1f, 1f })
                    {
                        o.Add(new BoxShape(At(deerHead + new Vector3(x * 0.12f, 0.2f, 0.05f)), q * RotZ(-x * 0.4f), new Vector3(0.03f, 0.35f, 0.03f), new Vector3(0.85f, 0.8f, 0.68f)));
                    }
                }
                break;
        }
    }

    /// <summary>The boxes of the Avian with Her body's centre at <paramref name="p"/>, facing <paramref name="heading"/>.</summary>
    /// <param name="p">Her body's centre, world.</param>
    /// <param name="heading">Her heading.</param>
    /// <param name="phase">The wing-beat phase, 0 to 1.</param>
    /// <param name="amplitude">The wing-beat amplitude, 0 to 1.</param>
    /// <param name="o">Where the boxes go.</param>
    public static void Avian(Vector3 p, float heading, float phase, float amplitude, List<BoxShape> o)
    {
        Quaternion q = RotY(heading);
        Vector3 At(Vector3 local) => p + Vector3.Transform(local, q);
        var robe = new Vector3(0.95f, 0.92f, 0.84f);
        var skin = new Vector3(0.78f, 0.6f, 0.47f);
        var hair = new Vector3(0.2f, 0.12f, 0.08f);
        var wing = new Vector3(0.97f, 0.97f, 1f);
        var tip = new Vector3(0.72f, 0.58f, 0.95f);
        o.Add(new BoxShape(At(new Vector3(0f, 0.18f, 0f)), q, new Vector3(0.42f, 0.62f, 0.24f), robe));
        o.Add(new BoxShape(At(new Vector3(0f, -0.42f, 0f)), q, new Vector3(0.46f, 0.6f, 0.3f), robe * 0.92f));
        o.Add(new BoxShape(At(new Vector3(0f, 0.64f, 0f)), q, new Vector3(0.21f, 0.26f, 0.23f), skin));
        o.Add(new BoxShape(At(new Vector3(0f, 0.72f, 0.05f)), q, new Vector3(0.24f, 0.16f, 0.22f), hair));
        foreach (float x in new[] { -1f, 1f })
        {
            o.Add(new BoxShape(At(new Vector3(x * 0.28f, 0.12f, 0f)), q, new Vector3(0.1f, 0.56f, 0.1f), skin));
            o.Add(new BoxShape(At(new Vector3(x * 0.1f, -0.9f, 0f)), q, new Vector3(0.12f, 0.42f, 0.12f), skin));
            // A wing from the shoulder blade, beating about the body's long axis.
            float beat = amplitude * MathF.Cos(phase * MathF.Tau) * 0.85f + 0.15f;
            Quaternion r = q * RotZ(x * beat);
            Vector3 shoulder = At(new Vector3(x * 0.15f, 0.32f, 0.14f));
            const float span = 1.55f;
            o.Add(new BoxShape(shoulder + Vector3.Transform(new Vector3(x * span * 0.5f, 0f, 0f), r), r, new Vector3(span, 0.05f, 0.62f), wing));
            o.Add(new BoxShape(shoulder + Vector3.Transform(new Vector3(x * span * 1.08f, -0.02f, 0.08f), r), r, new Vector3(span * 0.2f, 0.04f, 0.5f), tip));
        }
    }

    /// <summary>The marker colour of a highlight (yellow within reach, green ready), or null for none.</summary>
    /// <param name="highlight">The highlight.</param>
    /// <returns>The colour.</returns>
    public static Vector3? MarkerColour(Highlight highlight) => highlight switch
    {
        Highlight.InReach => new Vector3(1f, 0.92f, 0.1f),
        Highlight.Ready => new Vector3(0.2f, 1f, 0.3f),
        _ => null,
    };

    /// <summary>
    /// The highlight marker of an animal: a flat ring of 16 boxes on the ground around it and a
    /// bright diamond floating over it, pulsing and turning with <paramref name="time"/>.
    /// </summary>
    /// <param name="s">Its species.</param>
    /// <param name="position">Its feet, world.</param>
    /// <param name="colour">The marker's colour.</param>
    /// <param name="time">Seconds since the start.</param>
    /// <param name="o">Where the boxes go (17 of them).</param>
    public static void Marker(Species s, Vector3 position, Vector3 colour, float time, List<BoxShape> o)
    {
        float pulse = 0.5f + 0.5f * MathF.Sin(time * 6f);
        var ground = new Vector3(position.X, 0f, position.Z);
        float radius = s.Length() * 0.55f + 0.25f;
        for (int i = 0; i < 16; i++)
        {
            float a = i / 16f * MathF.Tau;
            Vector3 c = ground + new Vector3(MathF.Cos(a) * radius, 0.03f, MathF.Sin(a) * radius);
            o.Add(new BoxShape(c, RotY(-a), new Vector3(0.06f, 0.04f, radius * 0.32f), colour, true));
        }
        Vector3 top = ground + Vector3.UnitY * (s.Height() * 1.4f + 0.45f + 0.08f * pulse);
        o.Add(new BoxShape(top, RotY(time * 1.5f) * RotX(0.785f) * RotZ(0.785f), new Vector3(0.16f), colour, true));
    }
}
