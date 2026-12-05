# ForestGame

A small virtual-reality game for the Samsung HMD Odyssey, and the sample application of
CodeBrix.WebGpu.VR. The player stands in an Oregon forest, finds animals by their calls, leans
down and picks them up with both triggers, and hands them to the Avian, a winged figure who
comes down from the sky to receive each one. At 100 points the player is carried to one of four
temples.

The game is written in C#. The C# side holds the rules, loads the assets, describes the scene
and plays all of the sound; the headset, its cameras, the controllers, walking and every frame's
drawing belong to the VR library. Its text is drawn in the Doto font.

The sample has its own solution, `ForestGame.slnx`; it is not part of the repository's root
solution.

> **On Linux, NOTHING works until the headset's udev rules are installed.** Without them the
> game cannot open the headset's sensors, its cameras or the controllers ("permission denied"),
> and the desktop takes the controllers for a mouse. The rules are in
> `../../src/CodeBrix.WebGpu.VR.SamsungOdyssey/udev/`; install them once, with your own
> administrator rights:
>
> ```
> sudo install -m 0644 70-odyssey-hmd.rules /etc/udev/rules.d/70-odyssey-hmd.rules
> sudo udevadm control --reload-rules
> sudo udevadm trigger
> ```
>
> (or `sh install-udev-rules.sh` from that folder), then replug the headset and switch the
> controllers off and on. The controllers must be paired and trusted over Bluetooth once. The
> repository's `README.md` explains each rule.

## Playing

1. Install the udev rules (above), plug the headset in (HDMI and USB), switch both controllers on.
2. From this folder:

   ```
   dotnet run --project src/ForestGame -c Release
   ```

3. Put the headset on. Each controller first waits, parked in front of you with a bouncing arrow
   over its MENU button: hold it where its picture is shown and tap MENU. Then: left stick walks,
   right stick turns, lean down and pull both triggers to pick an animal up, face the Avian and
   let go to give it to Her. Hold MENU until the ring is full for the menu (RESUME, REALIGN,
   RECENTRE, RESTART, QUIT); both Windows buttons together recentre; the headset's volume
   buttons set the game's volume.

### Flying with the grip buttons

The grip button (under the middle finger) of each controller changes your altitude:

| Grip button | What it does |
|---|---|
| left, held | rise (about 2 m/s, easing in and out) up to the ceiling, 40 m above the ground - above the temples and most treetops (the tallest firs and cedars stand higher and still block there; a `ceiling` of 60 clears every tree) |
| right, held | come down (about 2 m/s), never below the ground |
| both together | drop fast (about 15 m/s, with the comfort vignette) straight down to the first thing below you; the drop goes on by itself |

- A tree, boulder, log or wall blocks you only while your feet are below its top: above it you walk
  over it. The forest's edge always holds.
- Coming down - either way - stops on the top of whatever is directly beneath you: the ground over
  clear ground, the top of a tree (over its trunk) or of a boulder, log or wall. You rest there
  until you walk clear of it, and can then come down further. The game never moves you sideways.
- Animals are picked up only on the ground (within 0.2 m of it); hovering over one, the game says
  LAND TO PICK UP. Letting go of an animal in the air (not to Her) puts it down on the ground below.
- The Avian takes an animal at any altitude: She comes in front of you at your eye level.
- Winning in the air: the fade to white happens where you are; the temple is entered on the ground.
  RESTART also puts you on the ground at the start.
- Footsteps sound while you walk, in the air too. A recentre in the air keeps your altitude.
- The drawing distance and the fog stay as they are: high up, the forest fades into the fog.

Useful options (all of them: `--help`):

| Option | What it does |
|---|---|
| `--seed S` | the forest (default: a new one each run; the seed is printed) |
| `--start-score N` | start with N points, e.g. 90 to reach the end quickly |
| `--temple T05\|T06\|T07\|T08` | the temple reached on winning (default: at random) |
| `--ipd MM` | the eye separation in millimetres (or `calibration`, `lenses`) |
| `--seconds N` | end after N seconds |
| `--record NAME` | record the session (cameras, motion sensor, controllers) for the maintainer tools |
| `--placeholder-visuals` | draw boxes instead of the models (quicker to start) |
| `--quality key=value,...` | change single visual quality values (the keys of the quality line printed at the start) |
| `--no-audio`, `--audio-device D` | no sound, or another output than the headset's headphones |
| `--diagnostic-win-at S` | a diagnostic: the game is won S seconds after it starts (the chime, the transport, the temple), to see or measure the transport without controllers |
| `--diagnostic-no-loading-display` | a diagnostic: the forest shown while it loads (no loading display), to measure what the loading display removes |

The comfort settings file is `~/.config/hmd/forest-game.json` (movement speed, snap angle,
vignette, seated play, lean, volume, the controller options `tap_heading_from_cameras`,
`hold_to_straighten`, `straighten_on_return`, the render scale, the
heads-up display's `hud`, `hud_size`, `hud_right_degrees` (28 by default), `hud_up_degrees` (22),
`hud_distance` (1.5 m), and flying: `rise_speed` and `descend_speed` (2 m/s), `drop_speed`
(15 m/s), `ceiling` (40 m above the ground) and `ground_tolerance` (0.2 m: within it you are on the
ground); with `vignette` on, rising and coming down are darkened too); the shared viewer settings file `~/.config/hmd/settings.json` gives the
eye separation and the display options every headset program uses. The game always aligns its controllers
by their menu taps with the cameras' ghosts shown (the library's `ControllerUse.Tracked`); the settings file
has no key that turns the controllers' position tracking or their ghosts off.

Every session writes a log: `forest-game-YYYYMMDD-HHMMSS.txt` in `$XDG_DATA_HOME/codebrix-hmd/captures`
(`~/.local/share/codebrix-hmd/captures` by default, or `$CODEBRIX_HMD_CAPTURES`), with the
start-up lines, what happens in the game (taking off, drops, landings on a top or the ground), a
status block every second (frame rate, late frames - frames that reached the display at least one
refresh late, each counted once -, GPU scene time and the GPU time of each
stage of a frame, render scale, the game's state with the altitude and how many obstacles block up
there, the controllers) and a summary at the end (with the highest altitude, the time in the air
and the drops); its last lines are the library's own closing lines (for each controller, how its LED ring was released).
The path is printed at the start and at the end. Quitting through the menu, Ctrl+C, closing the terminal window
and `--seconds` all close the session cleanly, which puts the controllers' LED rings back into their idle state.

## Building and testing

From this folder:

```
dotnet restore
dotnet build -c Release
dotnet test
```

The tests run the game on headless sessions of the VR library (no headset; simulated time):
the game's scripted sessions (a whole game to the temple with a restart and QUIT from
the menu, the quick end, the menu session), the flying session, the heads-up display, the placeholder world, the
models and the temples' walls, the game's own sound path rendered offline, and the forest drawn
on a GPU (skipped on a machine without one).

A scripted session can also be run by hand, without the headset:

```
dotnet run --project src/ForestGame -c Release -- --headless --script playthrough --seed 7 --gpu --captures DIR --sound-out DIR/session.wav
```

`--script` is `playthrough`, `menu`, `measure` (the GPU time per situation: forest places, the
hand-over, the transport, a temple outside and inside; with `--start-score 95`), `measure-forest`
or `fly` (with `--start-score 95`: up to the ceiling, onto a treetop, drops, blocked below a top
and free above it, no pick-up in the air, the hand-over and the win in the air, a recentre and
RESTART in the air). With `--gpu` the scripted moments are saved as images of both eyes; with the
headset's stored calibration in the captures folder (`samsung-hmd-odyssey-calibration.json`) the
images use its optics.

## Layout

| Folder | What it holds |
|---|---|
| `assets/` | The game's models, ground textures, font and sounds (`assets/ASSETS.txt` describes them; `assets/sounds/sounds.json` is the manifest of every sound). |
| `src/ForestGame/` | The application: `Program.cs` (command line, settings, the live frame loop, headless runs), `App/` (the game's glue to the VR session: events, rules, walking permissions and walk area, the menu's entries, the session log, the settings files), `Present/` (the model and placeholder visuals, the heads-up display, the visual quality, the temples' walls), `Headless/` (the scripted player and the headless runner). |
| `src/ForestGame.Rules/` | The rules: the forest generated from a seed, the animals, the Avian, picking up and handing over, scoring, the win and the temple, what the menu's entries mean for the game, the settings file, and the two interfaces through which the rules reach the outside (`IVisuals`, `ISounds`) with the presenter that keeps both in step with the simulation. No dependency on any VR, graphics or audio package. |
| `src/ForestGame.Sound/` | Everything about sound, on CodeBrix.Audio: the WAV assets read by their manifest, the voices that play them by the game's rules, and the binaural spatialiser and mixer that turn mono sources and the listener's head pose into the stereo stream, played on a chosen output device or rendered offline. |
| `src/ForestGame.Offline/` | A console program that plays a scripted session of the rules and the sound alone and writes the sound to a WAV file in the temporary folder. |
| `tests/ForestGame.Tests/` | The application's tests (above). |
| `tests/ForestGame.Rules.Tests/` | The rules' tests, including scripted sessions played to the win. |
| `tests/ForestGame.Sound.Tests/` | The sound's tests: the manifest and the assets, the timing rules, the output-device rule, and the spatialiser and mixer against reference renderings. |
| `tests/reference-audio/` | Reference renderings of fixed scenes made by the Rust audio engine the game's sounds come from (in this repository: `hmd-native-tools/crates/codebrix-hmd-audio`), with `scenes.json` describing them. |

## How the game uses the VR library

- It opens the headset with the profile from the SamsungOdyssey package, with the library's
  LOADING DISPLAY up from the first frame ("LOADING..." on a calm dark field), and hands the Doto
  font (`assets/fonts/Doto/`, SIL Open Font License 1.1) to the library for its text - also for
  the library's own text (the activation plate, hints, the menu, the loading line), from Doto's
  variable font at weight 900.
- Under the loading display it loads every model, texture, ground and sound of the forest, builds
  the forest, the animals, the Avian and the heads-up display, and asks the library to end the
  display once all of it is ready; the library draws it once unseen (nothing stalls on first
  use) and fades into the forest. The game's rules and clock start then; the controllers'
  activation starts then.
- Each update takes the newest frame's snapshot and the library's events, steps the rules,
  and sends everything that changed in one batch. The game is never on the frame path: a slow
  update or a garbage collection costs it a late update, never a missed refresh.
- The library runs the controllers' activation, the hold-MENU menu with its built-in RESUME,
  REALIGN and RECENTRE (the game adds RESTART and QUIT and reacts to their choice), and the
  walking with the thumbsticks inside the walk area the game describes: the forest's trunks,
  boulders and logs and its edge, or a temple's grounds and the walls and columns found from its
  geometry.
- The models are read and decoded in C#; the library uploads them on its loading thread.
- Nothing is loaded while the forest is played. At the win the view fades to the transport's
  warm white; while it is fully white the library's loading display takes over in the same white
  (no line), the temple is loaded at full speed and made ready, and the white holds (with the win
  chime playing) until it is; then the transport fades in at the temple. The hold takes about one
  second on the development laptop. A RESTART from a temple builds the forest again under the
  dark loading field.

## Packages

The sample references the VR library's three projects (`src/CodeBrix.WebGpu.VR.Core`,
`.LinuxX64`, `.SamsungOdyssey`) directly, because their packages are not published yet. Once they
are, the three `ProjectReference` lines in `src/ForestGame/ForestGame.csproj` become package
references to `CodeBrix.WebGpu.VR.Core.ApacheLicenseForever`,
`CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever` and
`CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever`.

`nuget.config` adds a local package folder beside nuget.org: when a CodeBrix package is used in
a build newer than its newest published version (CodeBrix.Audio, and through the VR library
CodeBrix.Graphics3D.Gltf2 and CodeBrix.Imaging), the sample pins that local build, and
restoring on another machine needs the folder until the newer versions are published. The
local feed is temporary: once those versions are on nuget.org its line is removed from
`nuget.config` (the repository's `MAINTAINER-README.txt`, LOCAL FEED, has the steps).

## Sound output

The game plays into the headset's own headphones. The device is one setting
(`--audio-device`):

- `headset` (the default): the headset's audio device, found by its USB id 04e8:7083;
- `usb:VVVV:PPPP`: the USB audio device with that id;
- `name:TEXT`: the first device whose name or system id contains TEXT;
- `id:ID`: the device whose system id is exactly ID (on PipeWire or PulseAudio, the sink name);
- `default`: the system's default output.

The system's default output and its volumes are never changed. When the headset's headphones
cannot be opened, the game prints its sound cues instead.

## Licence

The sample is covered by the repository's licence (`../../LICENSE`); the assets' own notices are
in `assets/THIRD-PARTY-NOTICES.txt` and `assets/ASSETS.txt`.
