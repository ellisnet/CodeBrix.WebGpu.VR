using System;

namespace ForestGame.Rules.Sim;

/// <summary>What the player's flight is doing.</summary>
public enum FlightState
{
    /// <summary>On the ground (within the ground tolerance of it).</summary>
    Grounded,
    /// <summary>In the air, not moving up or down.</summary>
    Hovering,
    /// <summary>Rising (the LEFT grip button held).</summary>
    Rising,
    /// <summary>Coming down (the RIGHT grip button held).</summary>
    Descending,
    /// <summary>Dropping fast to the first thing below (BOTH grip buttons pressed together).</summary>
    Dropping,
    /// <summary>Standing on the top of an obstacle (a treetop, a boulder, a wall), above the ground.</summary>
    Resting,
}

/// <summary>Something that happened to the flight in a step, for the log.</summary>
public enum FlightEvent
{
    /// <summary>The player left the ground.</summary>
    TookOff,
    /// <summary>A fast drop started (both grip buttons).</summary>
    DropStarted,
    /// <summary>The player came down onto the ground.</summary>
    LandedOnGround,
    /// <summary>The player came down onto the top of an obstacle and rests there.</summary>
    LandedOnTop,
    /// <summary>The player reached the ceiling.</summary>
    ReachedCeiling,
}

/// <summary>
/// The player's ALTITUDE: how far their play space's floor is above the ground, changed with the
/// controllers' grip buttons. The LEFT grip button held rises (eased in and out) up to the ceiling;
/// the RIGHT grip button held comes down; BOTH grip buttons pressed together start a fast drop straight
/// down that goes on by itself to the first thing below. Both ways down stop on the TOP of whatever is
/// directly beneath the player (the ground over clear ground, the top of a tree, boulder, log or wall
/// whose footprint holds them): the player rests there until they walk clear, and can then come down
/// further. Never below the ground, never above the ceiling. The player is never moved sideways.
/// </summary>
/// <remarks>
/// Speeds change at a limited rate (<see cref="EaseSeconds"/> to full speed; a drop
/// <see cref="DropEaseSeconds"/>), and the speed towards the ceiling or the support below is held to
/// what can still stop in the distance left at the END of the step (<see cref="StoppingSpeed"/>), so
/// every start and stop is smooth: the last step onto a top or the ground changes the speed by no
/// more than the easing allows.
/// </remarks>
public sealed class Flight
{
    /// <summary>Seconds from standing still to full rising or descending speed (and back).</summary>
    public const float EaseSeconds = 0.5f;

    /// <summary>Seconds from standing still to the full speed of a drop (and back, at its end).</summary>
    public const float DropEaseSeconds = 0.25f;

    /// <summary>Closer than this to the support below, the player is on it, metres.</summary>
    public const float Contact = 1e-4f;

    /// <summary>
    /// The fastest speed towards a stop <paramref name="distance"/> away that can still stop there at the
    /// deceleration <paramref name="accel"/> after a step of <paramref name="dt"/>: v = sqrt(2 a (d - v dt)),
    /// solved for v (so the distance shrinks smoothly to nothing, never overshot).
    /// </summary>
    /// <param name="distance">Metres to the stop.</param>
    /// <param name="accel">The deceleration, metres per second squared.</param>
    /// <param name="dt">The step, seconds.</param>
    /// <returns>Metres per second (0 or more).</returns>
    public static float StoppingSpeed(float distance, float accel, float dt)
    {
        float adt = accel * dt;
        return MathF.Max(-adt + MathF.Sqrt(adt * adt + 2f * accel * MathF.Max(distance, 0f)), 0f);
    }

    /// <summary>The player on the ground.</summary>
    public Flight()
    {
        Reset();
    }

    /// <summary>The play space's floor above the ground, metres (0 on the ground).</summary>
    public float Altitude { get; private set; }

    /// <summary>Vertical speed, metres per second (positive up).</summary>
    public float Speed { get; private set; }

    /// <summary>What the flight is doing.</summary>
    public FlightState State { get; private set; }

    /// <summary>A fast drop is under way (it goes on by itself until it lands).</summary>
    public bool Dropping => State == FlightState.Dropping;

    /// <summary>The height of what is directly beneath the player at the last step (0: the ground).</summary>
    public float Support { get; private set; }

    /// <summary>The highest altitude reached since the start, metres.</summary>
    public float Highest { get; private set; }

    /// <summary>Seconds spent in the air (above the ground tolerance) since the start.</summary>
    public float AirSeconds { get; private set; }

    /// <summary>Fast drops made since the start.</summary>
    public int Drops { get; private set; }

    /// <summary>Back on the ground, still, the counters kept (a teleport: the start, a restart, a temple's arrival).</summary>
    public void Land()
    {
        Altitude = 0f;
        Speed = 0f;
        Support = 0f;
        State = FlightState.Grounded;
    }

    /// <summary>On the ground with the counters cleared.</summary>
    public void Reset()
    {
        Land();
        Highest = 0f;
        AirSeconds = 0f;
        Drops = 0;
    }

    /// <summary>
    /// Advances the flight by <paramref name="dt"/> seconds.
    /// </summary>
    /// <param name="dt">Seconds.</param>
    /// <param name="rise">The LEFT grip button is held.</param>
    /// <param name="descend">The RIGHT grip button is held.</param>
    /// <param name="support">The top of the tallest obstacle whose footprint holds the player and whose top is not
    /// above them (0: none; the ground).</param>
    /// <param name="rules">The speeds, the ceiling and the ground tolerance.</param>
    /// <returns>What happened, if anything.</returns>
    public FlightEvent? Step(float dt, bool rise, bool descend, float support, in GameRules rules)
    {
        FlightEvent? happened = null;
        float floor = Math.Clamp(support, 0f, Altitude);
        Support = floor;
        float ceiling = MathF.Max(rules.Ceiling, floor);
        bool wasGrounded = Altitude <= rules.GroundTolerance;
        // Both grip buttons start a drop when there is room below; it goes on by itself.
        if (rise && descend && State != FlightState.Dropping && Altitude > floor + Contact)
        {
            State = FlightState.Dropping;
            Drops++;
            happened = FlightEvent.DropStarted;
        }
        bool dropping = State == FlightState.Dropping;
        float target = dropping ? -rules.DropSpeed
            : rise && !descend ? rules.RiseSpeed
            : descend && !rise ? -rules.DescendSpeed
            : 0f;
        float accel = dropping ? rules.DropSpeed / DropEaseSeconds : MathF.Max(rules.RiseSpeed, rules.DescendSpeed) / EaseSeconds;
        float speed = Speed + Math.Clamp(target - Speed, -accel * dt, accel * dt);
        // Held to what can still stop before the ceiling or the support (smooth stops).
        speed = MathF.Min(speed, StoppingSpeed(ceiling - Altitude, accel, dt));
        speed = MathF.Max(speed, -StoppingSpeed(Altitude - floor, accel, dt));
        float altitude = Altitude + speed * dt;
        if (speed <= 0f && altitude <= floor + Contact)
        {
            // Down on the support: exactly its top (an obstacle stops blocking from its top up).
            if (Altitude > floor + Contact || dropping)
            {
                happened = floor > rules.GroundTolerance ? FlightEvent.LandedOnTop : FlightEvent.LandedOnGround;
            }
            altitude = floor;
            speed = 0f;
            State = floor > rules.GroundTolerance ? FlightState.Resting : FlightState.Grounded;
        }
        else if (speed >= 0f && altitude >= ceiling - Contact)
        {
            if (Altitude < ceiling)
            {
                happened ??= FlightEvent.ReachedCeiling;
            }
            altitude = ceiling;
            speed = 0f;
            State = FlightState.Hovering;
        }
        else if (!dropping)
        {
            State = speed > 0f ? FlightState.Rising : speed < 0f ? FlightState.Descending : FlightState.Hovering;
        }
        Altitude = altitude;
        Speed = speed;
        if (Altitude > rules.GroundTolerance)
        {
            AirSeconds += dt;
            if (wasGrounded)
            {
                happened ??= FlightEvent.TookOff;
            }
        }
        Highest = MathF.Max(Highest, Altitude);
        return happened;
    }
}
