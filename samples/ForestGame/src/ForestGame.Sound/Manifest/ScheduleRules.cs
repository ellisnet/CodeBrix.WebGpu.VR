using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;
using ForestGame.Rules.Sim;

namespace ForestGame.Sound.Manifest;

/// <summary>A uniform random range U(lo, hi).</summary>
/// <param name="Lo">Lowest value.</param>
/// <param name="Hi">Highest value.</param>
public readonly record struct UniformRange(float Lo, float Hi);

/// <summary>An animal species' calling rules.</summary>
/// <param name="MeanPause">Mean pause between calls (calling), seconds.</param>
/// <param name="CallGroup">The group of its calls while waiting to be found.</param>
/// <param name="HeldGroup">The group of its calmer calls while carried.</param>
public readonly record struct SpeciesCalls(float MeanPause, string CallGroup, string HeldGroup);

/// <summary>
/// The game's timing and gain rules for its sounds, READ FROM THE MANIFEST's groups (their
/// scheduling, trigger, placement, game_gain and variation texts state them in numbers): call
/// timing, held calls, intensity, per-call and per-play pitch, birds, bells, the drone's send,
/// the hand-over duck and the Avian's cross-fades. A rule missing from the manifest is an error.
/// </summary>
public sealed class ScheduleRules
{
    /// <summary>Each species' calling rules.</summary>
    public IReadOnlyDictionary<Species, SpeciesCalls> Species { get; private init; }
    /// <summary>The first call comes this long after the emitter is created, seconds.</summary>
    public UniformRange FirstCall { get; private init; }
    /// <summary>The random factor of the pause.</summary>
    public UniformRange PauseFactor { get; private init; }
    /// <summary>The tempo is clamped to this range before it divides the pause.</summary>
    public UniformRange TempoClamp { get; private init; }
    /// <summary>The pause is divided by (IntensityBase + IntensitySlope x intensity).</summary>
    public float IntensityBase { get; private init; }
    /// <summary>See <see cref="IntensityBase"/>.</summary>
    public float IntensitySlope { get; private init; }
    /// <summary>A held animal's pause is this many times longer.</summary>
    public float HeldPauseFactor { get; private init; }
    /// <summary>On switching between calling and held, the next call comes after min(the wait still to go, this) seconds.</summary>
    public UniformRange HeldSwitch { get; private init; }
    /// <summary>A calling animal's loudness: LoudBase + LoudSlope x intensity.</summary>
    public float LoudBase { get; private init; }
    /// <summary>See <see cref="LoudBase"/>.</summary>
    public float LoudSlope { get; private init; }
    /// <summary>A held animal's loudness factor.</summary>
    public float HeldLoud { get; private init; }
    /// <summary>Each call is transposed by this many semitones around the individual's pitch.</summary>
    public UniformRange CallTranspose { get; private init; }
    /// <summary>Each interface one-shot's pitch shift, semitones.</summary>
    public UniformRange InterfaceTranspose { get; private init; }
    /// <summary>Seconds from the forest soundscape's start to the first bird phrase.</summary>
    public float BirdFirst { get; private init; }
    /// <summary>Seconds between bird phrases.</summary>
    public UniformRange BirdEvery { get; private init; }
    /// <summary>A bird phrase's pan.</summary>
    public UniformRange BirdPan { get; private init; }
    /// <summary>A bird phrase's gain to the ears (times the pan gains).</summary>
    public float BirdGain { get; private init; }
    /// <summary>A bird phrase's gain to the reverberation.</summary>
    public float BirdSend { get; private init; }
    /// <summary>Seconds from the temple soundscape's start to the first bell.</summary>
    public float BellFirst { get; private init; }
    /// <summary>Seconds between bells.</summary>
    public UniformRange BellEvery { get; private init; }
    /// <summary>A bell's pan.</summary>
    public UniformRange BellPan { get; private init; }
    /// <summary>A bell's gain to the reverberation.</summary>
    public float BellSend { get; private init; }
    /// <summary>The temple drone's (left + right) gain to the reverberation.</summary>
    public float DroneSend { get; private init; }
    /// <summary>How long the hand-over keeps the ambience and the animals quieter, seconds.</summary>
    public float DuckSeconds { get; private init; }
    /// <summary>The ambience bus during the duck.</summary>
    public float DuckAmbience { get; private init; }
    /// <summary>How long the points sound follows the hand-over sound, seconds.</summary>
    public float PointsDelay { get; private init; }
    /// <summary>The Avian's cross-fade between loops, seconds.</summary>
    public float WingCrossfade { get; private init; }
    /// <summary>The Avian's cross-fade into the hover loop, seconds.</summary>
    public float WingCrossfadeHover { get; private init; }
    /// <summary>The footsteps' pan (alternately minus and plus this).</summary>
    public float StepPan { get; private init; }

    private const string Num = @"(-?[0-9]+(?:\.[0-9]+)?)";

    private static float F(string s) => float.Parse(s, CultureInfo.InvariantCulture);

    private static Match Find(string text, string pattern, string where)
    {
        Match m = text == null ? Match.Empty : Regex.Match(text, pattern);
        if (!m.Success)
        {
            throw new InvalidDataException($"sounds.json: {where} does not state the rule /{pattern}/");
        }
        return m;
    }

    private static float One(string text, string pattern, string where) => F(Find(text, pattern, where).Groups[1].Value);

    private static UniformRange Two(string text, string pattern, string where)
    {
        Match m = Find(text, pattern, where);
        return new UniformRange(F(m.Groups[1].Value), F(m.Groups[2].Value));
    }

    /// <summary>Reads the rules from the manifest.</summary>
    /// <param name="manifest">The manifest.</param>
    /// <returns>The rules.</returns>
    /// <exception cref="InvalidDataException">A rule is not stated.</exception>
    public static ScheduleRules From(SoundManifest manifest)
    {
        var species = new Dictionary<Species, SpeciesCalls>();
        foreach (Species s in SpeciesInfo.All)
        {
            string call = $"animal-{s.Name()}-calling";
            string held = $"animal-{s.Name()}-held";
            float mean = One(manifest.Group(call).Scheduling, $@"pause = {Num} s \(the {s.Name()}'s mean pause\)", call + " scheduling");
            species[s] = new SpeciesCalls(mean, call, held);
        }
        SoundGroup raccoon = manifest.Group("animal-raccoon-calling");
        SoundGroup raccoonHeld = manifest.Group("animal-raccoon-held");
        SoundGroup birds = manifest.Group("ambience-forest-birds");
        SoundGroup bells = manifest.Group("ambience-temple-bells");
        SoundGroup drone = manifest.Group("ambience-temple-drone");
        SoundGroup handOver = manifest.Group("interface-hand-over");
        SoundGroup pickUp = manifest.Group("interface-pick-up");
        SoundGroup wings = manifest.Group("avian-wings");
        SoundGroup steps = manifest.Group("footsteps");
        return new ScheduleRules
        {
            Species = species,
            FirstCall = Two(raccoon.Scheduling, $@"U\({Num}, {Num}\) s after the emitter is created", "calling scheduling"),
            PauseFactor = Two(raccoon.Scheduling, $@"mean pause\) x U\({Num}, {Num}\)", "calling scheduling"),
            TempoClamp = Two(raccoon.Scheduling, $@"clamp\(tempo, {Num}, {Num}\)", "calling scheduling"),
            IntensityBase = One(raccoon.Scheduling, $@"\({Num} \+ [0-9.]+ x intensity\)", "calling scheduling"),
            IntensitySlope = One(raccoon.Scheduling, $@"\([0-9.]+ \+ {Num} x intensity\)", "calling scheduling"),
            HeldPauseFactor = One(raccoonHeld.Scheduling, $@"U\([0-9.]+, [0-9.]+\) x {Num} /", "held scheduling"),
            HeldSwitch = Two(raccoonHeld.Trigger, $@"min\(the wait still to go, U\({Num}, {Num}\) s\)", "held trigger"),
            LoudBase = One(raccoon.GameGain, $@"\({Num} \+ [0-9.]+ x intensity\)", "calling game_gain"),
            LoudSlope = One(raccoon.GameGain, $@"\([0-9.]+ \+ {Num} x intensity\)", "calling game_gain"),
            HeldLoud = One(raccoonHeld.GameGain, $@"10\^\(level_db/20\) x {Num}", "held game_gain"),
            CallTranspose = Two(raccoon.Variation, $@"further transposed by U\({Num}, {Num}\) semitones", "calling variation"),
            InterfaceTranspose = Two(pickUp.Variation, $@"pitch shift U\({Num}, {Num}\) semitones", "interface variation"),
            BirdFirst = One(birds.Scheduling, $@"First phrase {Num} s after", "birds scheduling"),
            BirdEvery = Two(birds.Scheduling, $@"then every U\({Num}, {Num}\) s", "birds scheduling"),
            BirdPan = Two(birds.Placement, $@"Panned at random, U\({Num}, {Num}\) per phrase", "birds placement"),
            BirdGain = One(birds.Placement, $@"times {Num}", "birds placement"),
            BirdSend = One(birds.GameGain, $@"x {Num} to the reverberation", "birds game_gain"),
            BellFirst = One(bells.Scheduling, $@"^{Num} s after the temple soundscape", "bells scheduling"),
            BellEvery = Two(bells.Scheduling, $@"then every U\({Num}, {Num}\) s", "bells scheduling"),
            BellPan = Two(bells.Placement, $@"Panned at random, U\({Num}, {Num}\) per bell", "bells placement"),
            BellSend = One(bells.GameGain, $@"x {Num} to the reverberation", "bells game_gain"),
            DroneSend = One(drone.GameGain, $@"\(left \+ right\) x {Num}", "drone game_gain"),
            DuckSeconds = One(handOver.Trigger, $@"for {Num} s the ambience bus drops", "hand-over trigger"),
            DuckAmbience = One(handOver.Trigger, $@"the ambience bus drops to {Num}", "hand-over trigger"),
            PointsDelay = One(handOver.Trigger, $@"{Num} s later the points sound", "hand-over trigger"),
            WingCrossfade = One(wings.Approximation, $@"over about {Num} s", "wings approximation"),
            WingCrossfadeHover = One(wings.Approximation, $@"a {Num} s cross-fade into the hover loop", "wings approximation"),
            StepPan = One(steps.Placement, $@"panned alternately -{Num} and", "footsteps placement"),
        };
    }
}
