using System;
using System.IO;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>
/// Where the game's assets are: the sample's <c>assets</c> folder (models, textures, the Doto
/// font, the sounds), found from <c>FOREST_GAME_ASSETS</c> or by looking upwards from the program's
/// folder, so that a build in the repository finds the folder without copying 360 MB next to the
/// program.
/// </summary>
public static class GameAssets
{
    /// <summary>The environment variable naming the asset folder explicitly.</summary>
    public const string EnvironmentVariable = "FOREST_GAME_ASSETS";

    /// <summary>The font the game hands to the VR library for its text (Doto, SIL Open Font License 1.1).</summary>
    public const string FontFile = "fonts/Doto/static/Doto-Black.ttf";

    /// <summary>Doto's variable font (axes ROND and wght): the library's own text (activation plate, hints, menu,
    /// loading line) is drawn in it at <see cref="InterfaceWeight"/>, made at that location of its design space.</summary>
    public const string VariableFontFile = "fonts/Doto/Doto-VariableFont_ROND,wght.ttf";

    /// <summary>The weight of the library's own text: Black, as the game's heads-up display.</summary>
    public const float InterfaceWeight = 900f;

    /// <summary>The library's own text's font: Doto's variable font at <see cref="InterfaceWeight"/> (null without the
    /// asset folder or the file). The game gives it to the session when it OPENS (<c>SessionOptions.InterfaceFont</c>), so
    /// the loading display's first frame is already in Doto.</summary>
    /// <param name="assets">The asset folder, or null.</param>
    /// <returns>The font, or null.</returns>
    public static CodeBrix.WebGpu.VR.Graphics.Text.Font InterfaceFont(string assets)
    {
        if (assets == null || !File.Exists(Path.Combine(assets, VariableFontFile))) { return null; }
        return CodeBrix.WebGpu.VR.Graphics.Text.Font.FromFile(Path.Combine(assets, VariableFontFile), CodeBrix.Imaging.Fonts.FontVariation.Weight(InterfaceWeight));
    }

    /// <summary>The asset folder, or null when there is none (the game then draws placeholder boxes).</summary>
    /// <returns>The folder's full path, or null.</returns>
    public static string FindFolder()
    {
        string named = Environment.GetEnvironmentVariable(EnvironmentVariable);
        if (!string.IsNullOrWhiteSpace(named))
        {
            return File.Exists(Path.Combine(named, "ASSETS.txt")) ? Path.GetFullPath(named) : null;
        }
        for (DirectoryInfo d = new DirectoryInfo(AppContext.BaseDirectory); d != null; d = d.Parent)
        {
            string candidate = Path.Combine(d.FullName, "assets");
            if (File.Exists(Path.Combine(candidate, "ASSETS.txt")))
            {
                return candidate;
            }
        }
        return null;
    }

    /// <summary>A temple's folder (and file) name.</summary>
    /// <param name="temple">The temple.</param>
    /// <returns>Its folder name.</returns>
    public static string TempleFolder(Temple temple) => temple switch
    {
        Temple.T05 => "T05_Violet_Lotus_of_the_Rain",
        Temple.T06 => "T06_Lotus_of_the_First_Ember",
        Temple.T07 => "T07_Aurora_Shell_Cathedral",
        _ => "T08_Crown_of_Living_Flame",
    };

    /// <summary>A temple's glTF file, relative to the asset folder.</summary>
    /// <param name="temple">The temple.</param>
    /// <returns>The relative path.</returns>
    public static string TempleFile(Temple temple) => "temples/" + TempleFolder(temple) + "/" + TempleFolder(temple) + ".gltf";

    /// <summary>A species' model file, relative to the asset folder.</summary>
    /// <param name="species">The species.</param>
    /// <returns>The relative path.</returns>
    public static string AnimalFile(Species species) => "animals/" + species switch
    {
        Species.Bunny => "animal-bunny.glb",
        Species.Beaver => "animal-beaver.glb",
        Species.Raccoon => "animal-raccoon.glb",
        Species.Fox => "animal-fox.glb",
        _ => "animal-deer.glb",
    };
}
