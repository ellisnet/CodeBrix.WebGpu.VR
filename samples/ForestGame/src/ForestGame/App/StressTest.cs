using System;
using System.Globalization;
using System.Threading;
using CodeBrix.WebGpu.VR;

namespace ForestGame.App;

/// <summary>
/// A diagnostic for the boundary "C# is never on the frame path": from 20 s into the session, for
/// 10 s, a forced full, blocking, compacting garbage collection every 30 updates and a
/// deliberately slow update (50 ms of sleep) three times in a row every 45 updates. The library
/// keeps drawing from the state it has, so the late frames must not rise; the log says how
/// many there were before, during and after.
/// </summary>
public sealed class StressTest
{
    /// <summary>When the stress begins, session seconds.</summary>
    public const double From = 20.0;

    /// <summary>How long it lasts, seconds.</summary>
    public const double Length = 10.0;

    private readonly SessionLog _log;
    private int _updates;
    private int _collections;
    private int _slow;
    private ulong? _missedBefore;
    private ulong? _missedAfterStress;
    private ulong _framesAtStart;
    private ulong _framesAtEnd;

    /// <summary>A stress test writing to <paramref name="log"/>.</summary>
    /// <param name="log">The session log.</param>
    public StressTest(SessionLog log)
    {
        _log = log;
    }

    /// <summary>Called after each update.</summary>
    /// <param name="input">The update's snapshot.</param>
    /// <param name="vr">The session.</param>
    public void After(FrameInput input, VrSession vr)
    {
        if (input.Time < From)
        {
            return;
        }
        if (input.Time < From + Length)
        {
            if (_missedBefore == null)
            {
                SessionStatistics s = vr.Statistics;
                _missedBefore = s.MissedFrames;
                _framesAtStart = s.Frames;
                _log.Say(string.Create(CultureInfo.InvariantCulture, $"[{input.Time,7:0.0} s] stress test begins: {s.MissedFrames} late frames so far in {s.Frames} frames"));
            }
            _updates++;
            if (_updates % 30 == 0)
            {
                GC.Collect(2, GCCollectionMode.Forced, true, true);
                GC.WaitForPendingFinalizers();
                _collections++;
            }
            if (_updates % 45 is 0 or 1 or 2)
            {
                Thread.Sleep(50);
                _slow++;
            }
            return;
        }
        if (_missedAfterStress == null && _missedBefore != null)
        {
            SessionStatistics s = vr.Statistics;
            _missedAfterStress = s.MissedFrames;
            _framesAtEnd = s.Frames;
            _log.Say(string.Create(CultureInfo.InvariantCulture,
                $"[{input.Time,7:0.0} s] stress test over: {_collections} forced full collections and {_slow} updates of 50 ms in {Length:0} s; the library drew {s.Frames - _framesAtStart} frames meanwhile, {s.MissedFrames - _missedBefore.Value} of them late (game updates run: {_updates})"));
        }
    }

    /// <summary>The closing line.</summary>
    /// <param name="vr">The session.</param>
    public void Report(VrSession vr)
    {
        if (_missedAfterStress is ulong after && !vr.IsClosed())
        {
            SessionStatistics s = vr.Statistics;
            _log.Say(string.Create(CultureInfo.InvariantCulture, $"stress test: late frames before {_missedBefore}, during {after - _missedBefore}, after {s.MissedFrames - after} (frames after: {s.Frames - _framesAtEnd})"));
        }
    }
}
