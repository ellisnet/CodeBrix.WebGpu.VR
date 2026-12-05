using System.Linq;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class RngTests
{
    [Fact]
    public void same_seed_same_numbers_and_ranges_hold()
    {
        //Arrange
        var a = new Rng(7);
        var b = new Rng(7);
        var c = new Rng(8);

        //Act
        ulong[] x = Enumerable.Range(0, 5).Select(_ => a.NextU64()).ToArray();
        ulong[] y = Enumerable.Range(0, 5).Select(_ => b.NextU64()).ToArray();

        //Assert
        x.Should().Equal(y);
        c.NextU64().Should().NotBe(x[0]);
        double sum = 0;
        for (int i = 0; i < 10000; i++)
        {
            float u = a.Unit();
            u.Should().BeInRange(0f, 0.99999994f);
            sum += u;
            a.Below(5).Should().BeLessThan(5);
            float r = a.Range(-2f, 3f);
            (r >= -2f && r < 3f).Should().BeTrue();
        }
        System.Math.Abs(sum / 10000.0 - 0.5).Should().BeLessThan(0.02);
    }

    [Fact]
    public void NextU64_matches_the_splitmix64_reference_sequence()
    {
        //Arrange
        // SplitMix64 seeded 0 (the generator XORs the seed with 0x6a09e667f3bcc909, so seed
        // 0x6a09e667f3bcc909 starts the published sequence from state 0).
        var rng = new Rng(0x6a09_e667_f3bc_c909UL);

        //Act
        ulong first = rng.NextU64();
        ulong second = rng.NextU64();

        //Assert
        first.Should().Be(0xe220a8397b1dcdafUL);
        second.Should().Be(0x6e789e6aa1b965f4UL);
    }
}
