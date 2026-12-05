using System;
using System.Diagnostics;
using System.IO;
using System.Threading.Tasks;
using SilverAssertions;
using Xunit;

namespace StereoPanels.Tests;

/// <summary>
/// Runs the sample program in its no-headset mode (<c>--headless --capture FOLDER</c>) as a separate process with a time
/// limit: it must finish, exit with 0 and write its picture of both eyes. A hang (for example a headless session that
/// waits for something that never comes) fails the test after the limit and the process is killed, instead of the run
/// stalling. The live-test marker of the maintainers is placed in the program's captures folder on purpose: a headless
/// session of the library must not wait for it.
/// </summary>
public class HeadlessRunTests
{
    private static readonly TimeSpan Limit = TimeSpan.FromSeconds(120);

    //The program's build beside this test's build: tests/StereoPanels.Tests/bin/C/F -> src/StereoPanels/bin/C/F
    private static string ProgramPath()
    {
        string here = AppContext.BaseDirectory;
        string marker = Path.Combine("tests", "StereoPanels.Tests");
        int at = here.LastIndexOf(marker, StringComparison.Ordinal);
        at.Should().BeGreaterThan(0, "the test runs from its own build folder");
        string path = here.Substring(0, at) + Path.Combine("src", "StereoPanels") + here.Substring(at + marker.Length);
        return Path.Combine(path, "StereoPanels.dll");
    }

    [Fact]
    public async Task The_headless_mode_finishes_in_time_and_writes_both_eyes()
    {
        //Arrange
        string program = ProgramPath();
        File.Exists(program).Should().BeTrue("the sample is built with the test (" + program + ")");
        string work = Path.Combine(Path.GetTempPath(), "stereo-panels-headless-" + Guid.NewGuid().ToString("N"));
        string capture = Path.Combine(work, "capture");
        string captures = Path.Combine(work, "captures");
        Directory.CreateDirectory(captures);
        File.WriteAllText(Path.Combine(captures, "OWNER_TESTING"), string.Empty);
        var start = new ProcessStartInfo("dotnet")
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
        };
        start.ArgumentList.Add(program);
        start.ArgumentList.Add("--headless");
        start.ArgumentList.Add("--capture");
        start.ArgumentList.Add(capture);
        start.Environment["CODEBRIX_HMD_CAPTURES"] = captures;

        try
        {
            //Act
            using Process run = Process.Start(start);
            var output = run.StandardOutput.ReadToEndAsync(TestContext.Current.CancellationToken);
            var errors = run.StandardError.ReadToEndAsync(TestContext.Current.CancellationToken);
            bool ended = run.WaitForExit(Limit);
            if (!ended)
            {
                run.Kill(entireProcessTree: true);
                run.WaitForExit();
            }

            //Assert
            string text = await output + await errors;
            ended.Should().BeTrue("the headless run must end within " + Limit.TotalSeconds + " s; it printed: " + text);
            if (text.Contains("no GPU", StringComparison.OrdinalIgnoreCase))
            {
                Assert.Skip("No GPU on this machine: " + text);
            }
            run.ExitCode.Should().Be(0, text);
            File.Exists(Path.Combine(capture, "stereo-panels-both-eyes.png")).Should().BeTrue(text);
        }
        finally
        {
            Directory.Delete(work, recursive: true);
        }
    }
}
