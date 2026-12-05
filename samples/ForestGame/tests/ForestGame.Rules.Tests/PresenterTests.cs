using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class PresenterTests
{
    [Fact]
    public void the_forest_is_loaded_once_with_every_animal_an_emitter()
    {
        //Arrange
        var game = new Game(new GameOptions(3, 0, null, GameRules.Create(false)));
        var v = new RecordingVisuals();
        var s = new SilentSounds();
        var p = new Presenter();
        var head = new Vector3(0f, 1.6f, 0f);

        //Act & Assert
        p.Sync(game, new GameEvent[0], v, s, head, 1f / 90f);
        // (The Rust test counts the placeholder boxes drawn for the level; here the level load itself is checked.)
        v.Loaded.Should().HaveCount(1);
        v.Loaded[0].Forest.Should().BeSameAs(game.Forest);
        v.Preloaded.Should().Equal(Level.OfTemple(game.DestinedTemple));
        v.Things.Should().HaveCount(game.Animals.Count + 1, "every animal and the Avian");
        s.Counts.Emitters.Should().Be(Presenter.AudibleAnimals + 1, "the two nearest animals and the Avian");
        p.Audible.Should().Equal(0u, 1u);
        s.Counts.Ambience.Should().Be(Ambience.Forest);
        p.Sync(game, new GameEvent[] { new GameEvent.Call(2, game.Animals[2].Species, Vector3.Zero) }, v, s, head, 1f / 90f);
        s.Counts.Calls.Should().Be(1ul);
        s.Counts.WingUpdates.Should().BeGreaterThanOrEqualTo(2ul);
        // The points chime comes after the hand-over sound.
        var handed = new GameEvent.HandedOver(0, Species.Bunny, 5, 5);
        p.Sync(game, new GameEvent[] { handed }, v, s, Vector3.Zero, 0.1f);
        s.Counts.Cues.Last().Should().Be(new Cue(CueKind.HandOver));
        for (int i = 0; i < 10; i++)
        {
            p.Sync(game, new GameEvent[0], v, s, Vector3.Zero, 0.1f);
        }
        s.Counts.Cues.Last().Should().Be(new Cue(CueKind.Points, 5));
        // Walking far away: other animals sound, still two.
        Vector3 far = game.Animals.OrderByDescending(a => Glam.Length(a.Position)).First().Position;
        for (int i = 0; i < 20; i++)
        {
            p.Sync(game, new GameEvent[0], v, s, far, 0.1f);
        }
        p.Audible.Should().HaveCount(2);
        p.Audible.Should().NotContain(0u);
        s.Counts.Emitters.Should().Be(3);
        v.Loaded.Should().HaveCount(1, "the forest is loaded once");
    }
}
