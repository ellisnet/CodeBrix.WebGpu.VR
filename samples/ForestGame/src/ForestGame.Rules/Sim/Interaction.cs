using System;
using System.Numerics;
using System.Runtime.CompilerServices;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Sim;

/// <summary>
/// The thresholds of the interaction rules (the Rust game's <c>Rules</c>).
/// </summary>
/// <remarks>
/// Picking up, hands tracked: both hands within <see cref="HandReach"/> plus half the animal's
/// length of its body's centre, and both triggers held. Always (also with stand-in positions):
/// the head within <see cref="PickReach"/> of the animal horizontally (plus half its length), the
/// animal not behind, the head lowered at least <see cref="Lean"/> below the calibrated eye
/// height (or, while the head's position is not tracked, looking down at least
/// <see cref="LookDown"/>), and both triggers held. Handing over (She must be hovering): hands
/// tracked: the animal within <see cref="GiveReachTracked"/> of Her, or the hands pushed forward
/// at least <see cref="Extend"/> towards Her while She is within <see cref="HandoverReach"/>;
/// always: facing Her (within <see cref="Facing"/>) and She within <see cref="HandoverReach"/>.
/// Picking up only at ground level: the play space's floor within <see cref="GroundTolerance"/> of the
/// ground (the lean is measured from that floor); handing over at any altitude. Flying
/// (<see cref="Flight"/>): <see cref="RiseSpeed"/>, <see cref="DescendSpeed"/>, <see cref="DropSpeed"/>
/// and <see cref="Ceiling"/>.
/// </remarks>
public struct GameRules
{
    /// <summary>Head to animal, horizontally, beyond half its length, metres.</summary>
    public float PickReach;
    /// <summary>How far the head must be lowered below the calibrated eye height, metres.</summary>
    public float Lean;
    /// <summary>Without head position: how far down the player must look, radians.</summary>
    public float LookDown;
    /// <summary>Tracked hands: each hand to the animal's body centre, beyond half its length, metres.</summary>
    public float HandReach;
    /// <summary>A trigger counts as held from this pull.</summary>
    public float TriggerHeld;
    /// <summary>A held trigger counts as released below this pull.</summary>
    public float TriggerReleased;
    /// <summary>The Avian within this horizontal distance of the head, metres.</summary>
    public float HandoverReach;
    /// <summary>Facing Her within this angle counts as facing Her, radians.</summary>
    public float Facing;
    /// <summary>Hands tracked: the animal within this distance of Her, metres.</summary>
    public float GiveReachTracked;
    /// <summary>Hands tracked: hands pushed this far forward towards Her, metres.</summary>
    public float Extend;
    /// <summary>A trigger must stay released this long to let go, seconds.</summary>
    public float ReleaseTime;
    /// <summary>Flying: rising speed with the LEFT grip button held, metres per second.</summary>
    public float RiseSpeed;
    /// <summary>Flying: descending speed with the RIGHT grip button held, metres per second.</summary>
    public float DescendSpeed;
    /// <summary>Flying: the speed of a drop (BOTH grip buttons), metres per second.</summary>
    public float DropSpeed;
    /// <summary>Flying: the highest the play space's floor rises above the ground, metres.</summary>
    public float Ceiling;
    /// <summary>A play space's floor within this height of the ground counts as on the ground (animals can be picked up), metres.</summary>
    public float GroundTolerance;

    /// <summary>Rules for a standing player (lean 0.3 m) or a seated one (lean 0.15 m).</summary>
    /// <param name="seated">Whether the player sits.</param>
    /// <returns>The rules.</returns>
    public static GameRules Create(bool seated) => new GameRules
    {
        PickReach = 0.9f,
        Lean = seated ? 0.15f : 0.3f,
        LookDown = Glam.ToRadians(35f),
        HandReach = 0.35f,
        TriggerHeld = 0.6f,
        TriggerReleased = 0.3f,
        HandoverReach = 2.2f,
        Facing = Glam.ToRadians(35f),
        GiveReachTracked = 0.8f,
        Extend = 0.3f,
        ReleaseTime = 0.12f,
        RiseSpeed = DefaultRiseSpeed,
        DescendSpeed = DefaultDescendSpeed,
        DropSpeed = DefaultDropSpeed,
        Ceiling = DefaultCeiling,
        GroundTolerance = DefaultGroundTolerance,
    };

    /// <summary>The default rising speed, metres per second.</summary>
    public const float DefaultRiseSpeed = 2f;
    /// <summary>The default descending speed, metres per second.</summary>
    public const float DefaultDescendSpeed = 2f;
    /// <summary>The default speed of a drop, metres per second.</summary>
    public const float DefaultDropSpeed = 15f;
    /// <summary>The default ceiling, metres above the ground.</summary>
    public const float DefaultCeiling = 40f;
    /// <summary>The default ground tolerance, metres.</summary>
    public const float DefaultGroundTolerance = 0.2f;
}

/// <summary>One hand as the rules see it.</summary>
public struct HandState
{
    /// <summary>A controller is connected for this hand.</summary>
    public bool Present;
    /// <summary>Its world position (a stand-in unless <see cref="Tracked"/>).</summary>
    public Vector3? Position;
    /// <summary>Whether the position is measured.</summary>
    public bool Tracked;
    /// <summary>Trigger pull, 0 to 1.</summary>
    public float Trigger;
    /// <summary>Its grip button is held (on these controllers the grip button is on or off).</summary>
    public bool Grip;
}

/// <summary>The two hands, left (0) and right (1), copied by value.</summary>
[InlineArray(2)]
public struct HandPair
{
    private HandState _element;

    /// <summary>Both hands the same.</summary>
    /// <param name="hand">The hand to copy into both.</param>
    /// <returns>The pair.</returns>
    public static HandPair Both(HandState hand)
    {
        var pair = new HandPair();
        pair[0] = hand;
        pair[1] = hand;
        return pair;
    }
}

/// <summary>The player as the rules see them for one frame.</summary>
public struct Player
{
    /// <summary>The head, world.</summary>
    public Pose Head;
    /// <summary>Whether the head position is tracked.</summary>
    public bool HeadTracked;
    /// <summary>The calibrated eye height (standing or seated), metres above the play space's floor.</summary>
    public float EyeHeight;
    /// <summary>The play space's floor above the ground, metres (0 on the ground; the altitude the frame was drawn at).</summary>
    public float Altitude;
    /// <summary>Left and right hands.</summary>
    public HandPair Hands;

    /// <summary>Whether both hands' positions are measured.</summary>
    public readonly bool HandsTracked()
    {
        foreach (HandState h in Hands)
        {
            if (!(h.Present && h.Tracked && h.Position.HasValue))
            {
                return false;
            }
        }
        return true;
    }

    /// <summary>The head's heading (where they look, horizontally).</summary>
    public readonly float GazeHeading() => Glam.HeadingOf(Head.Orientation);

    /// <summary>How far down they look, radians (positive: down).</summary>
    public readonly float LookDown()
    {
        Vector3 f = Glam.Rotate(Head.Orientation, new Vector3(0f, 0f, -1f));
        return MathF.Asin(-f.Y);
    }

    /// <summary>Whether their feet are on the ground (the play space's floor within the ground tolerance of it).</summary>
    /// <param name="rules">The thresholds.</param>
    /// <returns>True on the ground.</returns>
    public readonly bool OnGround(in GameRules rules) => Altitude <= rules.GroundTolerance;

    /// <summary>Whether their head is lowered enough to pick up (measured from the play space's floor).</summary>
    /// <param name="rules">The thresholds.</param>
    /// <returns>True when lowered.</returns>
    public readonly bool Lowered(in GameRules rules)
    {
        float drop = EyeHeight + Altitude - Head.Position.Y;
        return drop >= rules.Lean || (!HeadTracked && LookDown() >= rules.LookDown);
    }

    /// <summary>The middle of their hands (tracked or stand-in), if both have a position.</summary>
    public readonly Vector3? HandsMiddle()
    {
        if (Hands[0].Position is Vector3 a && Hands[1].Position is Vector3 b)
        {
            return (a + b) * 0.5f;
        }
        return null;
    }
}

/// <summary>How close the player is to picking up an animal.</summary>
public enum Reach
{
    /// <summary>Not near.</summary>
    Far,
    /// <summary>Near enough, but not lowered (or, tracked hands: not at the animal).</summary>
    Near,
    /// <summary>Near and lowered (or hands at it): pulling both triggers picks it up.</summary>
    Ready,
}

/// <summary>
/// The interaction rules: what counts as near an animal, leaning down, holding both triggers,
/// and handing an animal to the Avian, with and without tracked hand positions. Every rule
/// works with stand-in hand positions, and the rules for tracked hands only add to them, so a
/// hand flickering between tracked and stand-in never takes anything away.
/// </summary>
public static class Interaction
{
    /// <summary>How close <paramref name="player"/> is to picking up <paramref name="animal"/>.</summary>
    /// <param name="player">The player.</param>
    /// <param name="animal">The animal.</param>
    /// <param name="rules">The thresholds.</param>
    /// <returns>Far, near or ready.</returns>
    public static Reach ReachOf(in Player player, Animal animal, in GameRules rules)
    {
        // Animals are picked up only at ground level (handing over works at any altitude).
        if (!player.OnGround(rules))
        {
            return Reach.Far;
        }
        Vector3 body = animal.BodyCenter;
        Vector3 head = player.Head.Position;
        var horizontal = new Vector3(body.X - head.X, 0f, body.Z - head.Z);
        float distance = Glam.Length(horizontal);
        float half = animal.Species.Length() * 0.5f;
        // The lean-and-proximity rule always applies, so that a hand flickering between tracked
        // and stand-in never takes away what the head alone already allows.
        float ahead = Glam.Dot(Glam.HeadingForward(player.GazeHeading()), horizontal) / MathF.Max(distance, 1e-4f);
        Reach lean = distance > rules.PickReach + half || (distance > 0.45f && ahead < MathF.Cos(Glam.ToRadians(80f)))
            ? Reach.Far
            : player.Lowered(rules) ? Reach.Ready : Reach.Near;
        if (!player.HandsTracked())
        {
            return lean;
        }
        float size = half + rules.HandReach;
        bool at = true;
        foreach (HandState h in player.Hands)
        {
            if (!(h.Position is Vector3 p && Glam.Distance(p, body) <= size))
            {
                at = false;
            }
        }
        Reach hands = at ? Reach.Ready : distance <= rules.PickReach + half + 0.4f ? Reach.Near : Reach.Far;
        return (Reach)Math.Max((int)lean, (int)hands);
    }

    /// <summary>
    /// Whether releasing the triggers now gives the held animal (at <paramref name="animalAt"/>)
    /// to the Avian at <paramref name="avian"/> (who must be ready).
    /// </summary>
    /// <param name="player">The player.</param>
    /// <param name="animalAt">Where the held animal is.</param>
    /// <param name="avian">Where the Avian is.</param>
    /// <param name="rules">The thresholds.</param>
    /// <returns>True when letting go gives Her the animal.</returns>
    public static bool CanGive(in Player player, Vector3 animalAt, Vector3 avian, in GameRules rules)
    {
        Vector3 head = player.Head.Position;
        var toHer = new Vector3(avian.X - head.X, 0f, avian.Z - head.Z);
        float distance = Glam.Length(toHer);
        // Facing Her within reach always counts (tracking may flicker); tracked hands may also
        // give by reaching out to Her.
        float facing = MathF.Abs(Glam.WrapAngle(player.GazeHeading() - MathF.Atan2(-toHer.X, -toHer.Z)));
        if (distance <= rules.HandoverReach && facing <= rules.Facing)
        {
            return true;
        }
        if (player.HandsTracked())
        {
            if (Glam.Distance(animalAt, avian) <= rules.GiveReachTracked)
            {
                return true;
            }
            Vector3 dir = Glam.Div(toHer, MathF.Max(distance, 1e-4f));
            float pushed = player.HandsMiddle() is Vector3 m ? Glam.Dot(new Vector3(m.X - head.X, 0f, m.Z - head.Z), dir) : 0f;
            return pushed >= rules.Extend && distance <= rules.HandoverReach;
        }
        return false;
    }

    /// <summary>
    /// Where a held animal is shown: between the hands when they are tracked, otherwise in front
    /// of the chest (low enough not to hide the Avian).
    /// </summary>
    /// <param name="player">The player.</param>
    /// <returns>The animal's place, world.</returns>
    public static Vector3 HeldPosition(in Player player)
    {
        if (player.HandsTracked() && player.HandsMiddle() is Vector3 m)
        {
            return m;
        }
        Vector3 f = Glam.HeadingForward(player.GazeHeading());
        return player.Head.Position + f * 0.32f - Vector3.UnitY * 0.6f;
    }
}
