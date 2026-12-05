using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Animation.Planes;

/// <summary>
/// Motion blur as data: averages N sub-frames (rendered at moments spread across one frame's
/// shutter interval) into one frame, in premultiplied space, with the exact rules of
/// <c>DrawingFrameAccumulator</c> (which these methods use, and which avoids holding all
/// the sub-frames at once when they are rendered one after another).
/// </summary>
public static class DrawingMotionBlur
{
    /// <summary>
    /// Returns the evenly spaced sub-frame moments for one output frame: <paramref name="samples"/>
    /// times centred in equal slices of the shutter interval, which starts at
    /// <paramref name="frameTime"/> and lasts <c>shutter * frameDuration</c>. Sample i is at
    /// <c>frameTime + (i + 0.5) / samples * shutter * frameDuration</c>.
    /// </summary>
    /// <param name="frameTime">The start of the output frame, in seconds.</param>
    /// <param name="frameDuration">The output frame's duration, in seconds (1 / frame rate).</param>
    /// <param name="samples">The number of sub-frames, 1 or more.</param>
    /// <param name="shutter">The fraction of the frame the shutter is open (0.5 = the classic 180 degree shutter).</param>
    /// <returns>The sub-frame times, in increasing order.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="samples"/> is less than 1.</exception>
    public static double[] GetSampleTimes(double frameTime, double frameDuration, int samples, double shutter = 0.5)
    {
        if (samples < 1) { throw new ArgumentOutOfRangeException(nameof(samples)); }
        var times = new double[samples];
        double open = shutter * frameDuration;
        for (int i = 0; i < samples; i++) { times[i] = frameTime + ((i + 0.5) / samples * open); }
        return times;
    }

}
