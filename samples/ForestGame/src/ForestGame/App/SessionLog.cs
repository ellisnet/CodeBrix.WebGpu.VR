using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Threading;

namespace ForestGame.App;

/// <summary>
/// The session log: every line the game prints (start-up, what happens, the once-a-second status
/// lines, the library's own lines, the summary) goes to the console and to
/// <c>forest-game-YYYYMMDD-HHMMSS.txt</c> in the per-user captures folder, from which a play
/// session can be diagnosed afterwards.
/// </summary>
public sealed class SessionLog : IDisposable
{
    private readonly StreamWriter _file;
    private readonly bool _console;
    private readonly Lock _lock = new Lock();

    /// <summary>A log writing to <paramref name="path"/> (null: console only) and, when <paramref name="console"/>, to the console.</summary>
    /// <param name="path">The file, or null.</param>
    /// <param name="console">Also print every line.</param>
    public SessionLog(string path, bool console = true)
    {
        _console = console;
        if (path != null)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            _file = new StreamWriter(path, false) { AutoFlush = true };
            FilePath = path;
        }
    }

    /// <summary>The log file, or null.</summary>
    public string FilePath { get; }

    /// <summary>The per-user captures folder the library also uses: <c>$CODEBRIX_HMD_CAPTURES</c>, else <c>$XDG_DATA_HOME/codebrix-hmd/captures</c>, else <c>~/.local/share/codebrix-hmd/captures</c>.</summary>
    /// <returns>The folder.</returns>
    public static string CapturesFolder()
    {
        string named = Environment.GetEnvironmentVariable("CODEBRIX_HMD_CAPTURES");
        if (!string.IsNullOrWhiteSpace(named))
        {
            return named;
        }
        string data = Environment.GetEnvironmentVariable("XDG_DATA_HOME");
        if (string.IsNullOrWhiteSpace(data))
        {
            data = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".local", "share");
        }
        return Path.Combine(data, "codebrix-hmd", "captures");
    }

    /// <summary>A new log file's path, named with the current local time.</summary>
    /// <returns>The path.</returns>
    public static string NewPath() => Path.Combine(CapturesFolder(), "forest-game-" + DateTime.Now.ToString("yyyyMMdd-HHmmss", CultureInfo.InvariantCulture) + ".txt");

    /// <summary>Writes a line.</summary>
    /// <param name="line">The line.</param>
    public void Say(string line)
    {
        lock (_lock)
        {
            //The file first: after SIGHUP (the terminal window closed) the console may be gone, and the session must
            //still close and write its last lines
            _file?.WriteLine(line);
            if (_console)
            {
                try
                {
                    Console.WriteLine(line);
                }
                catch (IOException)
                {
                    //No terminal any more: the file has the line
                }
            }
        }
    }

    /// <summary>
    /// Writes the library's closing lines into the FILE only (the native library has already printed them to the
    /// console): the Log events of <see cref="CodeBrix.WebGpu.VR.VrSession.ClosingEvents"/> - for each controller
    /// what was sent to release its LED ring and what it answered, and the run's summary - so that the log's last
    /// lines say how the session ended.
    /// </summary>
    /// <param name="lines">The texts of the closing Log events, oldest first.</param>
    /// <returns>How many lines were written.</returns>
    public int SayClosingLines(IEnumerable<string> lines)
    {
        int n = 0;
        lock (_lock)
        {
            foreach (string line in lines)
            {
                if (n == 0)
                {
                    _file?.WriteLine("library, while closing:");
                }
                _file?.WriteLine("  " + line);
                n++;
            }
        }
        return n;
    }

    /// <inheritdoc />
    public void Dispose()
    {
        lock (_lock)
        {
            _file?.Dispose();
        }
    }
}
