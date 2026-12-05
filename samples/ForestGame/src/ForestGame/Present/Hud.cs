using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>
/// Everything the player reads that is the game's own, as the VR library's panels (the hold ring,
/// the menu, the controllers' activation plate and the connection messages are the library's):
/// </summary>
/// <remarks>
/// <list type="bullet">
/// <item>the HEADS-UP DISPLAY: the score (and in the temple the temple's name, a smaller second
/// line) small in the top right of the view, head-locked, 1.5 m in front of the eyes, the score
/// line 28 degrees right and 22 degrees up by default, its letters 1.2 degrees tall, on a faint
/// plate; place, size and on/off from the settings file (<see cref="HudSettings"/>);</item>
/// <item>MESSAGES just below it, as small, for as long as they matter ("LEAN DOWN TO PICK UP",
/// "+12 RACCOON!", "YOU WON!"), and the volume indicator in their place for 2 s;</item>
/// <item>the CONTROLS at the start, following the gaze lazily, until the first step or 10 s
/// (held back while a controller waits for its menu tap, so they never cover the library's
/// activation plate).</item>
/// </list>
/// Nothing critical is ever put in the corner display: what a player cannot work around (a
/// controller that will not start) is the library's large central plate. Text is in the game's
/// font (Doto) instead of the Rust game's dot font; sizes, places, colours and plates are the
/// Rust game's (a texel of its pictures is the same angle here).
/// </remarks>
public sealed class Hud : IDisposable
{
    private static readonly (byte, byte, byte, byte) White = (255, 255, 255, 255);
    private static readonly (byte, byte, byte, byte) Yellow = (255, 222, 40, 255);
    /// <summary>The temple's name: a light green, readable on the faint plate against a bright sky.</summary>
    private static readonly (byte, byte, byte, byte) LightGreen = (175, 255, 175, 255);
    private static readonly (byte, byte, byte, byte) Plate = (10, 14, 30, 215);
    /// <summary>The heads-up display's plate: faint, only enough to read the letters on a bright sky.</summary>
    private static readonly (byte, byte, byte, byte) HudPlate = (10, 14, 30, 160);
    private static readonly (byte, byte, byte, byte) MessagePlate = (10, 14, 30, 170);

    /// <summary>The controls, as shown at the start (and printed in the terminal).</summary>
    public const string Controls = "LEFT STICK: WALK\nRIGHT STICK: TURN\nLEAN DOWN + BOTH\nTRIGGERS: PICK UP\nFACE HER, LET GO:\nGIVE IT TO HER\nGRIP BUTTONS:\nLEFT UP, RIGHT\nDOWN, BOTH DROP\nTAP MENU: ALIGN\nHOLD MENU: MENU\nBOTH WINDOWS\nBUTTONS: RECENTRE\nHEADSET VOLUME\nBUTTONS: SOUND";

    /// <summary>How long the controls are shown at the start at most, seconds (counted from when the activation plate last showed).</summary>
    public const float ControlsSeconds = 10f;

    /// <summary>The controls go once the player has moved this far with the stick, metres.</summary>
    public const float ControlsUntilWalked = 0.2f;

    /// <summary>How long the points of a hand-over are shown, seconds.</summary>
    public const float PointsSeconds = 3f;

    /// <summary>How long "YOU WON!" is shown at the temple, seconds.</summary>
    public const float WonSeconds = 8f;

    /// <summary>How long the volume indicator is shown, seconds.</summary>
    public const float VolumeSeconds = 2f;

    /// <summary>Texels per font pixel of the score line and the messages (the Rust game's pictures: 7-pixel letters 4 texels a pixel).</summary>
    public const int Big = 4;

    /// <summary>Texels per font pixel of the temple's name.</summary>
    public const int Small = 3;

    /// <summary>The plates' margin, texels.</summary>
    public const int Pad = 10;

    /// <summary>The space between the heads-up display and the messages below it, texels.</summary>
    public const int Gap = 8;

    /// <summary>Lines of the temple's name are at most this many characters.</summary>
    public const int NameWidth = 13;

    /// <summary>The controls panel's width and height, metres (2.2 m away: about 22 degrees).</summary>
    public const float ControlsSize = 0.85f;

    /// <summary>How far in front the controls panel is, metres.</summary>
    public const float ControlsDistance = 2.2f;

    /// <summary>
    /// Text panels lie this much nearer than their plates, metres, scaled to the same angular size
    /// and place: the library draws panels back to front by their distance from each eye, and a
    /// word near a plate's edge must still come out nearer than the plate's centre.
    /// </summary>
    private const float TextLift = 0.03f;

    private readonly VrSession _vr;
    private readonly HudSettings _settings;
    private readonly HudText _text;
    private HudPanel _scorePlate;
    private HudPanel _scoreWord;
    private HudPanel _scoreNumber;
    private HudPanel _scoreName;
    private (uint Score, string Name)? _scoreShown;
    private Vector2 _scoreSize;
    private float _scoreBelow;
    private float _scoreBottom;
    private (Vector2 Offset, Vector2 Size) _wordAt;
    private (Vector2 Offset, Vector2 Size) _numberAt;
    private (Vector2 Offset, Vector2 Size) _nameAt;
    private HudPanel _prompt;
    private string _promptText;
    private Vector2 _promptSize;
    private HudPanel _controlsPlate;
    private HudPanel _controlsText;
    private HudPanel _volumePlate;
    private HudPanel _volumeText;
    private Vector2 _volumeSize;
    private (Vector2 Offset, Vector2 Size) _volumeTextAt;
    private float _volumeUntil = float.NegativeInfinity;
    private float _controlsFrom;

    /// <summary>The game's panels (made on the first update), in <paramref name="vr"/>, as <paramref name="settings"/> say, in <paramref name="text"/>'s font.</summary>
    /// <param name="vr">The session.</param>
    /// <param name="settings">The heads-up display's settings.</param>
    /// <param name="text">The font to draw with.</param>
    public Hud(VrSession vr, HudSettings settings, HudText text)
    {
        _vr = vr ?? throw new ArgumentNullException(nameof(vr));
        _settings = settings;
        _text = text ?? new HudText(null);
    }

    /// <summary>Pictures made so far (text or pixels).</summary>
    public int Pictures { get; private set; }

    /// <summary>CPU time spent making pictures, microseconds.</summary>
    public double PictureMicros { get; private set; }

    /// <summary>The score element's plate (null before the first update).</summary>
    public HudPanel ScorePanel => _scorePlate;

    /// <summary>The message panel (null until there is a message).</summary>
    public HudPanel MessagePanel => _prompt;

    /// <summary>The controls panel's plate (null until shown).</summary>
    public HudPanel ControlsPanel => _controlsPlate;

    /// <summary>The volume indicator's plate (null until shown).</summary>
    public HudPanel VolumePanel => _volumePlate;

    /// <summary>The message shown last (empty: none).</summary>
    public string MessageText => _promptText;

    /// <summary>
    /// Every panel this display made, with a name, for tests (the score element's parts, the
    /// message, the controls, the volume indicator).
    /// </summary>
    public IEnumerable<(string Name, HudPanel Panel)> Panels
    {
        get
        {
            foreach ((string n, HudPanel p) in new[] { ("score", _scorePlate), ("score-word", _scoreWord), ("score-number", _scoreNumber), ("temple-name", _scoreName), ("message", _prompt), ("controls", _controlsPlate), ("controls-text", _controlsText), ("volume", _volumePlate), ("volume-text", _volumeText) })
            {
                if (p != null)
                {
                    yield return (n, p);
                }
            }
        }
    }

    /// <summary><paramref name="text"/> broken into lines of at most <paramref name="width"/> characters at spaces (the words kept exactly as they are).</summary>
    /// <param name="text">The text.</param>
    /// <param name="width">The longest line.</param>
    /// <returns>The lines, joined by '\n'.</returns>
    public static string WrapWords(string text, int width)
    {
        var lines = new List<string>();
        foreach (string word in text.Split(' '))
        {
            if (lines.Count > 0 && lines[^1].Length + 1 + word.Length <= width)
            {
                lines[^1] += " " + word;
            }
            else
            {
                lines.Add(word);
            }
        }
        return string.Join("\n", lines);
    }

    /// <summary>The message for the game's state (empty: none).</summary>
    /// <param name="game">The game.</param>
    /// <param name="nameInHud">The heads-up display shows the temple's name (otherwise "YOU WON!" carries it).</param>
    /// <returns>The message.</returns>
    public static string Prompt(Game game, bool nameInHud)
    {
        float played = game.Stats.Played;
        switch (game.Phase.Kind)
        {
            case PhaseKind.Transport:
                return string.Empty;
            case PhaseKind.Temple:
                if (game.Phase.T >= WonSeconds)
                {
                    return string.Empty;
                }
                return nameInHud ? "YOU WON!" : "YOU WON!\n" + WrapWords(game.Phase.Temple.Name(), NameWidth);
        }
        if (game.WonFor != null)
        {
            return "100 POINTS!\nYOU WON!";
        }
        if (game.Held != null)
        {
            return game.CanGive ? "LET GO NOW\nTO GIVE IT" : game.Avian.Ready ? "FACE HER\nAND LET GO" : "SHE IS\nCOMING";
        }
        if (game.LastPoints is (Species species, uint points, float at) && played - at < PointsSeconds)
        {
            return "+" + points.ToString(CultureInfo.InvariantCulture) + "\n" + species.Name().ToUpperInvariant() + "!";
        }
        if (game.AnimalBelow != null)
        {
            return "LAND TO\nPICK UP";
        }
        return game.Candidate switch
        {
            (_, Reach.Ready) when game.BothTriggers => "PICKING UP",
            (_, Reach.Ready) => "PULL BOTH\nTRIGGERS",
            (_, Reach.Near) when game.BothTriggers => "TRIGGERS OK:\nNOW LEAN DOWN",
            (_, Reach.Near) => "LEAN DOWN\nTO PICK UP",
            _ when game.BothTriggers => "TRIGGERS OK:\nGO TO AN ANIMAL",
            _ when played < ControlsSeconds + 6f => "FIND ANIMALS\nBY THEIR SOUND",
            _ => string.Empty,
        };
    }

    /// <summary>Metres per texel of the heads-up display's and the messages' pictures (its letters are <see cref="HudSettings.ScoreLetterDegrees"/> times the size tall).</summary>
    public float Texel => _settings.Distance * MathF.Tan(HudSettings.ScoreLetterDegrees * _settings.Size * MathF.PI / 180f) / (7 * Big);

    /// <summary>A head-locked placement of a panel of <paramref name="size"/> whose centre is <paramref name="below"/> metres under the score line's place, moved <paramref name="offset"/> metres (x right, y up) and lifted towards the eyes by <paramref name="lift"/>.</summary>
    private PanelPlacement Corner(float below, Vector2 size, Vector2 offset = default, float lift = 0f)
    {
        Quaternion turn = Quaternion.CreateFromYawPitchRoll(-_settings.RightDegrees * MathF.PI / 180f, _settings.UpDegrees * MathF.PI / 180f, 0f);
        float k = (_settings.Distance - lift) / _settings.Distance;
        Vector3 at = Vector3.Transform(new Vector3(offset.X, -below + offset.Y, -_settings.Distance) * k, turn);
        return new PanelPlacement(PanelAnchor.Head, new Pose(turn, at), size * k, PanelLayer.Overlay);
    }

    /// <summary>Where the messages (and the volume indicator) go: just below the heads-up display, or in its place when it is off.</summary>
    private float MessageBelow(Vector2 size) => _settings.Shown ? _scoreBottom + Gap * Texel + size.Y * 0.5f : 0f;

    private void Count(Stopwatch watch)
    {
        Pictures++;
        PictureMicros += watch.Elapsed.TotalMilliseconds * 1000.0;
    }

    /// <summary>
    /// Brings the panels up to date with the game: <paramref name="walked"/> is how far the
    /// player has moved with the stick (the controls go once the player walks),
    /// <paramref name="time"/> the seconds since the start, <paramref name="activationShowing"/>
    /// whether the library shows its activation plate now (a controller waits for its menu tap, or
    /// a connection message is up): the controls wait for it.
    /// </summary>
    /// <param name="game">The game.</param>
    /// <param name="walked">Metres walked with the stick.</param>
    /// <param name="time">Seconds since the start.</param>
    /// <param name="activationShowing">The library's activation plate is up.</param>
    public void Update(Game game, float walked, float time, bool activationShowing)
    {
        if (activationShowing)
        {
            _controlsFrom = time;
        }
        bool paused = game.Paused;
        bool transport = game.Phase.Kind == PhaseKind.Transport;
        // The controls' time (counted from when the activation plate last showed); while the
        // plate shows they are hidden but keep their place, so the message waits too.
        bool showControls = time - _controlsFrom < ControlsSeconds && walked < ControlsUntilWalked && game.Stats.PickedUp == 0 && !paused;
        string name = game.Phase.Kind == PhaseKind.Temple ? game.Phase.Temple.Name() : null;
        if (_scoreShown is not { } shown || shown.Score != game.Score || shown.Name != name)
        {
            DrawScore(game.Score, name);
            _scoreShown = (game.Score, name);
        }
        bool scoreVisible = _settings.Shown && !paused && !transport;
        PlaceScore(scoreVisible);
        // The message below it.
        string message = Prompt(game, _settings.Shown);
        if (message.Length > 0 && message != _promptText)
        {
            var watch = Stopwatch.StartNew();
            TextMeasure m = _text.Measure(message, 7 * Big);
            var content = _text.Content(message, 7 * Big, Yellow);
            content.PlateColor = Colour(MessagePlate);
            content.Padding = Pad;
            content.CornerRadius = 10;
            var full = new TextMeasure(m.Width + 2 * Pad, m.Height + 2 * Pad, m.CapTop + Pad, m.CapBlock, m.LineSpacing);
            _promptSize = new Vector2(full.Width, full.Height) * Texel;
            _prompt ??= new HudPanel(_vr, Corner(MessageBelow(_promptSize), _promptSize));
            _prompt.SetText(content, full);
            Count(watch);
        }
        bool volumeShown = time < _volumeUntil;
        if (_prompt != null)
        {
            _prompt.Place(Corner(MessageBelow(_promptSize), _promptSize));
            // (Not while the game is on hold for a REALIGN: the library's central plate says
            // what to do then.)
            _prompt.Show(message.Length > 0 && !paused && !game.OnHold && !transport && !showControls && !volumeShown);
        }
        _promptText = message;
        // The controls at the start, following the gaze lazily.
        bool controlsShown = showControls && !activationShowing;
        if (controlsShown && _controlsPlate == null)
        {
            DrawControls();
        }
        _controlsPlate?.Show(controlsShown);
        _controlsText?.Show(controlsShown);
        // The volume indicator, in the messages' place for two seconds.
        if (_volumePlate != null)
        {
            float below = MessageBelow(_volumeSize);
            _volumePlate.Place(Corner(below, _volumeSize));
            _volumeText.Place(Corner(below, _volumeTextAt.Size, _volumeTextAt.Offset, TextLift));
            _volumePlate.Show(volumeShown && !paused);
            _volumeText.Show(volumeShown && !paused);
        }
    }

    private static CodeBrix.WebGpu.VR.Graphics.Color4 Colour((byte R, byte G, byte B, byte A) c) => new CodeBrix.WebGpu.VR.Graphics.Color4(c.R / 255f, c.G / 255f, c.B / 255f, c.A / 255f);

    /// <summary>
    /// The heads-up display: "SCORE n" (the word white, the number yellow) and, when given, the
    /// temple's name below it, smaller, on one faint plate; the parts are panels of their own
    /// laid out as the Rust game's single picture.
    /// </summary>
    private void DrawScore(uint score, string templeName)
    {
        var watch = Stopwatch.StartNew();
        float big = 7 * Big;
        float small = 7 * Small;
        string number = score.ToString(CultureInfo.InvariantCulture);
        string line = "SCORE " + number;
        float sw = _text.Width(line, big);
        float sh = big;
        string name = templeName == null ? null : WrapWords(templeName, NameWidth);
        TextMeasure nm = name == null ? default : _text.Measure(name, small);
        float width = MathF.Ceiling(MathF.Max(sw, name == null ? 0f : nm.Width)) + 2 * Pad;
        float height = 2 * Pad + sh + (name == null ? 0f : Gap + nm.CapBlock);
        float row = Pad + sh / 2f;
        float t = Texel;
        _scoreSize = new Vector2(width, height) * t;
        _scoreBelow = (height * 0.5f - row) * t;
        _scoreBottom = (height - row) * t;
        _scorePlate ??= new HudPanel(_vr, Corner(_scoreBelow, _scoreSize));
        byte[] plate = PlatePixels((int)width, (int)height, 10, HudPlate);
        _scorePlate.SetPixels(plate, (int)width, (int)height);
        // The line centred; each part drawn in its own colour at its place in the line.
        float left = width / 2f - sw / 2f;
        _wordAt = Part("SCORE", big, left + _text.Width("SCORE", big) / 2f, row, width, height);
        _numberAt = Part(number, big, left + sw - _text.Width(number, big) / 2f, row, width, height);
        _scoreWord ??= new HudPanel(_vr, Corner(_scoreBelow, _wordAt.Size, _wordAt.Offset, TextLift));
        _scoreWord.SetText(_text.Content("SCORE", big, White), _text.Measure("SCORE", big));
        _scoreNumber ??= new HudPanel(_vr, Corner(_scoreBelow, _numberAt.Size, _numberAt.Offset, TextLift));
        _scoreNumber.SetText(_text.Content(number, big, Yellow), _text.Measure(number, big));
        if (name != null)
        {
            _nameAt = Part(name, small, width / 2f, Pad + sh + Gap + nm.CapBlock / 2f, width, height);
            _scoreName ??= new HudPanel(_vr, Corner(_scoreBelow, _nameAt.Size, _nameAt.Offset, TextLift));
            _scoreName.SetText(_text.Content(name, small, LightGreen), nm);
        }
        Count(watch);
    }

    /// <summary>Where a text part goes: its capitals' block centred at (<paramref name="x"/>, <paramref name="y"/>) in a picture of <paramref name="width"/> x <paramref name="height"/> texels; returns its offset from the picture's centre and its size, metres.</summary>
    private (Vector2 Offset, Vector2 Size) Part(string text, float letter, float x, float y, float width, float height)
    {
        TextMeasure m = _text.Measure(text, letter);
        float t = Texel;
        // The part's picture centre sits CapCentreBelowMiddle above its capitals' centre.
        float cx = x;
        float cy = y - m.CapCentreBelowMiddle;
        return (new Vector2(cx - width / 2f, height / 2f - cy) * t, new Vector2(m.Width, m.Height) * t);
    }

    private void PlaceScore(bool visible)
    {
        if (_scorePlate == null)
        {
            return;
        }
        _scorePlate.Place(Corner(_scoreBelow, _scoreSize));
        _scoreWord.Place(Corner(_scoreBelow, _wordAt.Size, _wordAt.Offset, TextLift));
        _scoreNumber.Place(Corner(_scoreBelow, _numberAt.Size, _numberAt.Offset, TextLift));
        _scorePlate.Show(visible);
        _scoreWord.Show(visible);
        _scoreNumber.Show(visible);
        if (_scoreName != null)
        {
            _scoreName.Place(Corner(_scoreBelow, _nameAt.Size, _nameAt.Offset, TextLift));
            _scoreName.Show(visible && _scoreShown?.Name != null);
        }
    }

    private void DrawControls()
    {
        var watch = Stopwatch.StartNew();
        float letter = 7 * 3;
        TextMeasure m = _text.Measure(Controls, letter);
        int side = (int)MathF.Ceiling(MathF.Max(m.Width, m.CapBlock)) + 4 * Pad;
        float metres = ControlsSize / side;
        _controlsPlate = new HudPanel(_vr, PanelPlacement.FollowGaze(ControlsDistance, 0.05f, new Vector2(ControlsSize)));
        _controlsPlate.SetPixels(PlatePixels(side, side, 16, Plate), side, side);
        // The text centred on the plate: its capitals' block in the middle.
        var size = new Vector2(m.Width, m.Height) * metres;
        float k = (ControlsDistance - TextLift) / ControlsDistance;
        _controlsText = new HudPanel(_vr, PanelPlacement.FollowGaze(ControlsDistance - TextLift, (0.05f + m.CapCentreBelowMiddle * -metres) * k, size * k));
        _controlsText.SetText(_text.Content(Controls, letter, White), m);
        Count(watch);
    }

    /// <summary>Shows the volume indicator at <paramref name="step"/> for two seconds from <paramref name="time"/>, in the messages' place (the message waits meanwhile).</summary>
    /// <param name="step">The volume step, 0 to 10.</param>
    /// <param name="time">Seconds since the start.</param>
    public void ShowVolume(byte step, float time)
    {
        var watch = Stopwatch.StartNew();
        string text = "VOLUME " + step.ToString(CultureInfo.InvariantCulture);
        float big = 7 * Big;
        TextMeasure tm = _text.Measure(text, big);
        int steps = GameSettings.VolumeSteps;
        const int bar = 12;
        const int space = 6;
        int tallest = 8 + 3 * (steps - 1);
        int bars = steps * (bar + space) - space;
        int width = Math.Max(tm.Width, bars) + 2 * Pad;
        int height = 2 * Pad + (int)big + Gap + tallest;
        byte[] rgba = PlatePixels(width, height, 10, MessagePlate);
        int bottom = height - Pad;
        int x0 = (width - bars) / 2;
        for (int k = 0; k < steps; k++)
        {
            int barH = 8 + k * 3;
            FillRect(rgba, width, x0 + k * (bar + space), bottom - barH, bar, barH, 2, k < step ? Yellow : ((byte)70, (byte)70, (byte)80, (byte)255));
        }
        _volumeSize = new Vector2(width, height) * Texel;
        _volumeTextAt = Part(text, big, width / 2f, Pad + big / 2f, width, height);
        float below = MessageBelow(_volumeSize);
        _volumePlate ??= new HudPanel(_vr, Corner(below, _volumeSize));
        _volumePlate.SetPixels(rgba, width, height);
        _volumeText ??= new HudPanel(_vr, Corner(below, _volumeTextAt.Size, _volumeTextAt.Offset, TextLift));
        _volumeText.SetText(_text.Content(text, big, White), tm);
        _volumePlate.Place(Corner(below, _volumeSize));
        _volumeText.Place(Corner(below, _volumeTextAt.Size, _volumeTextAt.Offset, TextLift));
        _volumePlate.Show(true);
        _volumeText.Show(true);
        _volumeUntil = time + VolumeSeconds;
        Count(watch);
    }

    /// <summary>A plate: a rounded rectangle filling a picture of <paramref name="width"/> x <paramref name="height"/>.</summary>
    /// <param name="width">Width, pixels.</param>
    /// <param name="height">Height, pixels.</param>
    /// <param name="radius">Corner radius, pixels.</param>
    /// <param name="colour">Its colour (sRGB, straight alpha).</param>
    /// <returns>RGBA8 pixels, rows top first.</returns>
    public static byte[] PlatePixels(int width, int height, int radius, (byte R, byte G, byte B, byte A) colour)
    {
        var rgba = new byte[width * height * 4];
        FillRect(rgba, width, 0, 0, width, height, radius, colour);
        return rgba;
    }

    /// <summary>Fills a rounded rectangle into an RGBA8 picture (pixels outside the corners' circles are left).</summary>
    private static void FillRect(byte[] rgba, int stride, int x, int y, int w, int h, int radius, (byte R, byte G, byte B, byte A) c)
    {
        int r = Math.Min(radius, Math.Min(w, h) / 2);
        for (int j = 0; j < h; j++)
        {
            for (int i = 0; i < w; i++)
            {
                // Distance from the nearest corner circle's centre, for pixels in a corner square.
                float dx = i < r ? r - i - 0.5f : i >= w - r ? i - (w - r) + 0.5f : 0f;
                float dy = j < r ? r - j - 0.5f : j >= h - r ? j - (h - r) + 0.5f : 0f;
                if (dx > 0f && dy > 0f && dx * dx + dy * dy > r * r)
                {
                    continue;
                }
                int o = ((y + j) * stride + x + i) * 4;
                rgba[o] = c.R;
                rgba[o + 1] = c.G;
                rgba[o + 2] = c.B;
                rgba[o + 3] = c.A;
            }
        }
    }

    /// <inheritdoc />
    public void Dispose()
    {
        foreach ((_, HudPanel p) in Panels)
        {
            p.Dispose();
        }
    }
}
