using System;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// A problem a <see cref="DrawingSession"/> noticed that did not stop it drawing - text with
/// characters its font lacks, for example - or a message the application added. Taken with
/// <see cref="DrawingSession.TakeReports"/>; each distinct report is made ONCE in a session's life.
/// Immutable.
/// </summary>
public sealed class SessionReport : IEquatable<SessionReport>
{
    /// <summary>
    /// Creates a report.
    /// </summary>
    /// <param name="kind">What the report is about.</param>
    /// <param name="message">The message, in plain English, saying what happened and what to do about it.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="kind"/> is not defined.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="message"/> is null or white space.</exception>
    public SessionReport(SessionReportKind kind, string message)
    {
        if (!Enum.IsDefined(kind)) { throw new ArgumentOutOfRangeException(nameof(kind)); }
        if (String.IsNullOrWhiteSpace(message)) { throw new ArgumentException("A report needs a message.", nameof(message)); }
        Kind = kind;
        Message = message;
    }

    /// <summary>What the report is about.</summary>
    public SessionReportKind Kind { get; }

    /// <summary>The message.</summary>
    public string Message { get; }

    /// <inheritdoc />
    public bool Equals(SessionReport other)
        => other != null && Kind == other.Kind && String.Equals(Message, other.Message, StringComparison.Ordinal);

    /// <inheritdoc />
    public override bool Equals(object obj) => Equals(obj as SessionReport);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Kind, StringComparer.Ordinal.GetHashCode(Message));

    /// <inheritdoc />
    public override string ToString() => $"{Kind}: {Message}";
}
