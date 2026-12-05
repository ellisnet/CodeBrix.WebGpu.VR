using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace ForestGame.App;

/// <summary>Statistics of a series of times: count, mean, median, 99th percentile and largest.</summary>
/// <param name="Count">How many.</param>
/// <param name="Mean">The mean.</param>
/// <param name="Median">The median.</param>
/// <param name="P99">The 99th percentile.</param>
/// <param name="Max">The largest.</param>
public readonly record struct TimeStats(int Count, double Mean, double Median, double P99, double Max)
{
    /// <summary>The statistics of <paramref name="values"/>, or null when there are none.</summary>
    /// <param name="values">The times.</param>
    /// <returns>The statistics.</returns>
    public static TimeStats? Of(IEnumerable<double> values)
    {
        double[] sorted = values.Where(double.IsFinite).OrderBy(v => v).ToArray();
        if (sorted.Length == 0)
        {
            return null;
        }
        double At(double q) => sorted[Math.Min(sorted.Length - 1, (int)(q * sorted.Length))];
        return new TimeStats(sorted.Length, sorted.Average(), At(0.5), At(0.99), sorted[^1]);
    }

    /// <summary>One line: "mean 1.23 ms, median ..., p99 ..., max ... (n frames)".</summary>
    /// <param name="unit">The unit's name.</param>
    /// <returns>The line.</returns>
    public string Describe(string unit) => string.Create(CultureInfo.InvariantCulture,
        $"mean {Mean:0.00} {unit}, median {Median:0.00} {unit}, p99 {P99:0.00} {unit}, max {Max:0.00} {unit} ({Count} samples)");
}
