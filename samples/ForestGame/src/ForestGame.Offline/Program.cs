using System;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading;
using ForestGame.Sound.Game;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Output;

namespace ForestGame.Offline;

/// <summary>The offline proof of the forest game's rules and sound.</summary>
public static class Program
{
    /// <summary>
    /// Runs the scripted session and writes its sound to a WAV file under the temporary folder.
    /// Options: <c>--out FILE</c> (the WAV file), <c>--list-devices</c> (prints the output
    /// devices CodeBrix.Audio sees; opens nothing), <c>--play DEVICE</c> (plays the session live
    /// on that device instead: <c>headset</c>, <c>default</c>, <c>usb:VVVV:PPPP</c>, <c>name:TEXT</c>,
    /// <c>id:ID</c>).
    /// </summary>
    /// <param name="args">The command line.</param>
    /// <returns>0 on success.</returns>
    public static int Main(string[] args)
    {
        string output = Path.Combine(Path.GetTempPath(), "forest-game-offline", "session.wav");
        string play = null;
        for (int i = 0; i < args.Length; i++)
        {
            switch (args[i])
            {
                case "--out" when i + 1 < args.Length:
                    output = args[++i];
                    break;
                case "--play" when i + 1 < args.Length:
                    play = args[++i];
                    break;
                case "--list-devices":
                    foreach (OutputDeviceInfo d in AudioOutput.ListDevices())
                    {
                        Console.WriteLine($"{(d.IsDefault ? "*" : " ")} {d.Name}  [{d.Backend}: {d.OsDeviceId}]");
                    }
                    Console.WriteLine($"headset (usb:{OutputDeviceSetting.HeadsetUsbId}) keys: {AudioOutput.UsbKeys(OutputDeviceSetting.HeadsetUsbId)}");
                    return 0;
                default:
                    Console.Error.WriteLine("usage: ForestGame.Offline [--out FILE.wav] [--list-devices] [--play DEVICE]");
                    return 2;
            }
        }
        SoundBank bank = SoundBank.Load(SoundBank.FindSoundsFolder());
        var engine = new ForestSoundEngine(bank);
        if (play != null)
        {
            return PlayLive(engine, new OutputDeviceSetting(play));
        }
        var session = new ScriptedSession(engine);
        bool reached = session.Run();
        foreach ((float time, var e) in session.Log.Where(l => l.Event is not ForestGame.Rules.Sim.GameEvent.Call))
        {
            Console.WriteLine(string.Create(CultureInfo.InvariantCulture, $"{time,7:0.00} {e}"));
        }
        float[] audio = session.Audio.ToArray();
        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(output)));
        WavFiles.WriteFloat(output, audio, 2);
        float peak = audio.Length == 0 ? 0f : audio.Max(MathF.Abs);
        Console.WriteLine(string.Create(CultureInfo.InvariantCulture,
            $"{(reached ? "reached the temple" : "did NOT reach the temple")}; {session.Time:0.0} s simulated; sound: {audio.Length / 2} frames, peak {peak:0.000}, {engine.PlayLog.Count} one-shots ({string.Join(", ", engine.PlayLog.Select(p => p.Id))}), {engine.StepsPlayed} footsteps ({session.FootstepsInTheAir} in the air); handed over {session.HandOverAltitude:0.0} m up; highest {session.Game.Flight.Highest:0.0} m"));
        Console.WriteLine("written: " + output);
        return reached ? 0 : 1;
    }

    private static int PlayLive(ForestSoundEngine engine, OutputDeviceSetting device)
    {
        // The session runs in real time while the device's callback renders the sound.
        var session = new LiveSession(engine);
        using AudioOutput output = AudioOutput.Open(device, engine);
        Console.WriteLine($"playing on {output.Device.Name} [{output.Device.OsDeviceId}]");
        session.Run();
        return 0;
    }

    private sealed class LiveSession
    {
        private readonly ForestSoundEngine _engine;

        public LiveSession(ForestSoundEngine engine)
        {
            _engine = engine;
        }

        public void Run()
        {
            // A forest ambience with one calling raccoon in front for ten seconds.
            _engine.Mixer.SetAmbience(ForestGame.Sound.Mixing.AmbienceKind.Forest);
            _engine.CreateEmitter(ForestGame.Sound.Mixing.EmitterVoice.Animal(ForestGame.Rules.Sim.Species.Raccoon),
                new System.Numerics.Vector3(1f, 0.2f, -3f), ForestGame.Sound.Mixing.Variation.FromSeed(1001));
            Thread.Sleep(TimeSpan.FromSeconds(10));
        }
    }
}
