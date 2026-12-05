using System;
using System.IO;
using ForestGame.App;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

public class SessionLogTests
{
    [Fact]
    public void SayClosingLines_writes_the_library_closing_lines_at_the_end_of_the_file()
    {
        //Arrange
        string path = Path.Combine(Path.GetTempPath(), "forest-game-log-test-" + Guid.NewGuid().ToString("N") + ".txt");
        string[] closing =
        {
            "left controller: LEDs released (reinit: dimmed to intensity 1; re-initialise answered in 4 ms) in 31 ms",
            "right controller: LEDs released (reinit: dimmed to intensity 1; re-initialise answered in 5 ms) in 33 ms",
        };

        try
        {
            //Act
            int written;
            using (var log = new SessionLog(path, console: false))
            {
                log.Say("summary:");
                written = log.SayClosingLines(closing);
            }

            //Assert
            string[] lines = File.ReadAllLines(path);
            written.Should().Be(2);
            lines.Should().HaveCount(4);
            lines[1].Should().Be("library, while closing:");
            lines[2].Should().Be("  " + closing[0]);
            lines[3].Should().Be("  " + closing[1]);
        }
        finally
        {
            File.Delete(path);
        }
    }

    [Fact]
    public void SayClosingLines_writes_nothing_when_there_are_none()
    {
        //Arrange
        string path = Path.Combine(Path.GetTempPath(), "forest-game-log-test-" + Guid.NewGuid().ToString("N") + ".txt");

        try
        {
            //Act
            int written;
            using (var log = new SessionLog(path, console: false))
            {
                written = log.SayClosingLines(Array.Empty<string>());
            }

            //Assert
            written.Should().Be(0);
            File.ReadAllText(path).Should().BeEmpty();
        }
        finally
        {
            File.Delete(path);
        }
    }
}
