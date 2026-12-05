using System.Numerics;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Present;

/// <summary>
/// The sound side of the game: the listener, a positional emitter per sounding animal with its
/// species' voice and calls, the Avian's wing beats, one-shot cues, footsteps and ambience.
/// </summary>
public interface ISounds
{
    /// <summary>A short name for the start-up lines.</summary>
    string Name { get; }

    /// <summary>Where the listener's head is (world).</summary>
    /// <param name="head">The head pose.</param>
    void SetListener(in Pose head);

    /// <summary>Creates or moves a positional emitter.</summary>
    /// <param name="id">The thing's handle.</param>
    /// <param name="voice">What it sounds like.</param>
    /// <param name="position">Where, world.</param>
    void SetEmitter(uint id, Voice voice, Vector3 position);

    /// <summary>Removes an emitter.</summary>
    /// <param name="id">The thing's handle.</param>
    void RemoveEmitter(uint id);

    /// <summary>
    /// The simulation says the emitter <paramref name="id"/> calls now (an animal's voice). An
    /// audio engine with its own call timing may ignore it.
    /// </summary>
    /// <param name="id">The thing's handle.</param>
    void Call(uint id);

    /// <summary>The animal emitter <paramref name="id"/> is carried (calmer voice) or not.</summary>
    /// <param name="id">The thing's handle.</param>
    /// <param name="held">Whether it is carried.</param>
    void SetHeld(uint id, bool held);

    /// <summary>How present an emitter is, 0 to 1 (an animal calls a little more often and louder).</summary>
    /// <param name="id">The thing's handle.</param>
    /// <param name="value">0 to 1.</param>
    void SetIntensity(uint id, float value)
    {
    }

    /// <summary>
    /// The Avian's wings at <paramref name="position"/>: beat phase (0 to 1, 0 at the top of the
    /// stroke), beats per second, and Her presence (0.3 flying, 1 hovering in front of the player).
    /// </summary>
    /// <param name="position">Her position, world.</param>
    /// <param name="phase">Wing-beat phase.</param>
    /// <param name="beatsPerSecond">Beat rate.</param>
    /// <param name="presence">Presence, 0.3 or 1.</param>
    void Wings(Vector3 position, float phase, float beatsPerSecond, float presence);

    /// <summary>A one-shot cue, at a place or (null) in the head.</summary>
    /// <param name="cue">The cue.</param>
    /// <param name="position">Where, world; null: in the head.</param>
    void PlayCue(Cue cue, Vector3? position);

    /// <summary>The player's walking speed (m/s, 0: standing), for footsteps.</summary>
    /// <param name="speed">Metres per second.</param>
    void Footsteps(float speed);

    /// <summary>The background.</summary>
    /// <param name="ambience">Forest or a temple.</param>
    void SetAmbience(Ambience ambience);

    /// <summary>Pauses (menu open) or resumes everything but cues.</summary>
    /// <param name="paused">Whether paused.</param>
    void SetPaused(bool paused);

    /// <summary>
    /// The game's own master volume (linear gain, 0 silent, 1 the designed level, 2 the loudest).
    /// Never changes the system's audio settings.
    /// </summary>
    /// <param name="gain">Linear gain.</param>
    void SetVolume(float gain);

    /// <summary>Called once per frame after the others.</summary>
    /// <param name="dt">Seconds since the last frame.</param>
    void Update(float dt);

    /// <summary>A line for the once-a-second status output, if there is something to say (null: nothing).</summary>
    string StatusLine => null;
}
