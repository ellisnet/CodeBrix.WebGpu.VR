using System.Linq;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class SpeciesInfoTests
{
    [Fact]
    public void bigger_animals_score_more_and_raccoons_are_well_paid()
    {
        //Arrange
        Species[] bySize = { Species.Bunny, Species.Raccoon, Species.Beaver, Species.Fox, Species.Deer };

        //Act
        uint total = (uint)SpeciesInfo.All.Sum(s => s.Points() * s.Count());

        //Assert
        bySize.Zip(bySize.Skip(1)).All(w => w.First.Length() < w.Second.Length()).Should().BeTrue();
        SpeciesInfo.All.Select(s => s.Points()).Should().Equal(5u, 8u, 12u, 12u, 15u);
        total.Should().BeGreaterThanOrEqualTo(200u, "plenty to reach 100");
    }
}
