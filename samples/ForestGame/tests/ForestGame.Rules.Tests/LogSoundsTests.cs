using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class LogSoundsTests
{
    [Fact]
    public void DirectionWords_tells_directions_relative_to_the_head()
    {
        //Arrange
        var head = new Pose(Glam.FromRotationY(System.MathF.PI / 2f), new Vector3(0f, 1.6f, 0f));

        //Assert
        // Looking west (-X): something to the north (-Z) is to the right.
        LogSounds.DirectionWords(head, new Vector3(0f, 0f, -5f)).Should().Be("5 m right");
        LogSounds.DirectionWords(head, new Vector3(-8f, 0f, 0f)).Should().Be("8 m ahead");
        LogSounds.DirectionWords(head, new Vector3(-3f, 0f, 3f)).Should().Be("4 m ahead-left");
        LogSounds.DirectionWords(head, new Vector3(6f, 0f, 0f)).Should().Be("6 m behind");
    }
}
