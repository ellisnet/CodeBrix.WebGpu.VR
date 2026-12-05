using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class AnimalTests
{
    [Fact]
    public void Populate_places_every_species_on_free_ground_with_starters_near()
    {
        //Arrange
        Forest forest = Forest.Generate(11);

        //Act
        List<Animal> animals = Animal.Populate(forest, 11);

        //Assert
        foreach (Species s in SpeciesInfo.All)
        {
            animals.Count(a => a.Species == s).Should().Be(s.Count(), s.ToString());
        }
        foreach (Animal a in animals)
        {
            forest.Blocked(new Vector2(a.Position.X, a.Position.Z), a.Species.Length() * 0.4f).Should().BeFalse();
        }
        animals.Count(a => Glam.Length(a.Position) < 7f).Should().BeGreaterThanOrEqualTo(2);
        Animal.Populate(forest, 11).SequenceEqual(animals).Should().BeTrue();
    }

    [Fact]
    public void animals_wander_lazily_near_home_and_call_now_and_then()
    {
        //Arrange
        Forest forest = Forest.Generate(3);
        List<Animal> animals = Animal.Populate(forest, 3);
        Vector3[] start = animals.Select(a => a.Position).ToArray();
        const float dt = 1f / 90f;
        var calls = new int[animals.Count];
        float maxSpeed = 0f;
        var seen = new HashSet<string>();

        //Act
        int frames = (int)(120f / dt);
        for (int f = 0; f < frames; f++)
        {
            for (int i = 0; i < animals.Count; i++)
            {
                Animal a = animals[i];
                Vector3 before = a.Position;
                if (a.Update(dt, forest))
                {
                    calls[i]++;
                }
                seen.Add(a.Activity.Name);
                float v = Glam.Length(new Vector2(a.Position.X - before.X, a.Position.Z - before.Z)) / dt;
                maxSpeed = System.MathF.Max(maxSpeed, v);
                Glam.Length(new Vector2(a.Position.X - a.Home.X, a.Position.Z - a.Home.Z)).Should().BeLessThan(Animal.HomeRadius + 3.5f);
                (a.Position.Y >= 0f && a.Position.Y <= a.Species.Height() * Animal.HopHeight + 1e-3f).Should().BeTrue();
            }
        }

        //Assert
        maxSpeed.Should().BeLessThanOrEqualTo(0.46f, "lazy");
        calls.All(c => c >= 8 && c <= 45).Should().BeTrue(string.Join(",", calls));
        foreach (string name in new[] { "idle", "turn", "walk", "hop" })
        {
            seen.Should().Contain(name);
        }
        int moved = animals.Zip(start).Count(p => Glam.Length(p.First.Position - p.Second) > 0.5f);
        moved.Should().BeGreaterThan(animals.Count / 2);
    }

    [Fact]
    public void SetDown_lands_on_free_ground_and_wanders_from_there()
    {
        //Arrange
        Forest forest = Forest.Generate(4);
        List<Animal> animals = Animal.Populate(forest, 4);
        Animal a = animals[0];
        a.Activity = Activity.Held;
        Vector3 tree = forest.Trees[0].Position;

        //Act
        a.SetDown(tree + new Vector3(0f, 1f, 0f), 0.3f, forest);

        //Assert
        forest.Blocked(new Vector2(a.Position.X, a.Position.Z), a.Species.Length() * 0.4f).Should().BeFalse();
        a.Position.Y.Should().Be(0f);
        a.Home.Should().Be(a.Position);
        a.Activity.Kind.Should().Be(ActivityKind.Idle);
    }
}
