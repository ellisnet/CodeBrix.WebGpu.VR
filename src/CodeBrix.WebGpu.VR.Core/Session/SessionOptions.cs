using System;
using System.Drawing;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// How a live session opens (<see cref="VrSession.Open"/>); the defaults are the native runtime's.
/// </summary>
public sealed class SessionOptions
{
    /// <summary>The settings that may also change while the session runs (eye separation, render scale, ...).</summary>
    public RuntimeSettings Settings { get; set; } = new RuntimeSettings();

    /// <summary>Track the head's position with the headset's cameras (else rotation only). On.</summary>
    public bool PositionTracking { get; set; } = true;

    /// <summary>Use the motion controllers. On.</summary>
    public bool Controllers { get; set; } = true;

    /// <summary>
    /// What the application uses the controllers for - ONE choice, made when the session opens:
    /// <see cref="VR.ControllerUse.Tracked"/> (the default: each controller aligned by its menu tap, its parked
    /// picture and camera ghost always shown meanwhile) or <see cref="VR.ControllerUse.InputsOnly"/> (buttons,
    /// sticks, trackpad and trigger from the moment it connects; no alignment, no pose, nothing drawn). See
    /// <see cref="VR.ControllerUse"/> for why there is no third way.
    /// </summary>
    public ControllerUse ControllerUse { get; set; } = ControllerUse.Tracked;

    /// <summary>At an accepted menu tap, take the controller's heading from the cameras. On.</summary>
    public bool TapHeadingFromCameras { get; set; } = true;

    /// <summary>
    /// Whether both eyes are drawn in one pass: the same value as <c>Settings.Multiview</c>
    /// (<see cref="RuntimeSettings.Multiview"/>), which may also change while the session runs. Default
    /// <see cref="RuntimeSettings.DefaultMultiview"/>.
    /// </summary>
    public MultiviewMode Multiview
    {
        get => (Settings ?? new RuntimeSettings()).Multiview;
        set => (Settings ??= new RuntimeSettings()).Multiview = value;
    }

    /// <summary>Multisampling of the scene's eye passes, 1 or 4 (4 smooths edges at a GPU cost). 1.</summary>
    public int Msaa { get; set; } = 1;

    /// <summary>The most anisotropic filtering of the scene's textures, 1 (off) to 16. 1.</summary>
    public int MaxAnisotropy { get; set; } = 1;

    /// <summary>The eye height (metres above the world floor) the floor is calibrated to at every recentre. 1.6.</summary>
    public float CalibratedEyeHeight { get; set; } = 1.6f;

    /// <summary>The panel mode (null: the profile's native mode).</summary>
    public Size? DisplayMode { get; set; }

    /// <summary>The panel refresh rate, Hz (null: the mode's highest).</summary>
    public float? DisplayHz { get; set; }

    /// <summary>The command queue's capacity, bytes (0: 64 MiB).</summary>
    public long QueueBytes { get; set; }

    /// <summary>Where logs and recordings go (null: the per-user captures folder chosen at run time).</summary>
    public string OutputFolder { get; set; }

    /// <summary>Record the session's sensor data under this name (null: no recording).</summary>
    public string Record { get; set; }

    /// <summary>With a recording: camera frames only for the first this many minutes (null: all). 10.</summary>
    public double? RecordMinutes { get; set; } = 10;

    /// <summary>With a recording: keep one room frame set in this many (0 none, 1 all). 6.</summary>
    public int RecordRoomEvery { get; set; } = 6;

    /// <summary>Open with the LOADING DISPLAY up (null, the default: the world from the first frame): the session's
    /// first frame is already the complete loading field, so nothing of a world that is not loaded yet is ever seen. End
    /// it with <see cref="SessionLoading.EndWhenReady"/> once the application has sent what it loads.</summary>
    public LoadingOptions Loading { get; set; }

    /// <summary>
    /// The font of the library's OWN text from the session's FIRST frame (null, the default: the built-in dot font until
    /// <see cref="VrSession.InterfaceFont"/> is set): the same as setting <see cref="VrSession.InterfaceFont"/> before
    /// anything else, but in force before the first frame is drawn - so a session opened with the <see cref="Loading"/>
    /// display up shows its line in this font from the start. Make it first with
    /// <see cref="Graphics.Text.Font.FromBytes(byte[], CodeBrix.Imaging.Fonts.FontVariation[])"/> (its bytes and
    /// variation settings, for example Doto at weight 900).
    /// </summary>
    public Graphics.Text.Font InterfaceFont { get; set; }

    internal unsafe Interop.NSessionOptions ToNative(byte* outputFolder, int outputFolderLen, byte* record, int recordLen)
    {
        Interop.NRuntimeSettings s = (Settings ?? new RuntimeSettings()).ToNative();
        if (Msaa != 1 && Msaa != 4)
        {
            throw new ArgumentOutOfRangeException(nameof(Msaa), "Msaa must be 1 or 4.");
        }

        return new Interop.NSessionOptions
        {
            Size = (uint)sizeof(Interop.NSessionOptions),
            RenderScaleMode = s.RenderScaleMode,
            RenderScale = s.RenderScale,
            DynMin = s.DynMin,
            DynMax = s.DynMax,
            DynStart = s.DynStart,
            DynTargetMs = s.DynTargetMs,
            Reproject = s.Reproject,
            RecentreOnPutOn = s.RecentreOnPutOn,
            PositionTracking = Interop.Native.Flag(PositionTracking),
            Controllers = Interop.Native.Flag(Controllers),
            TapHeadingFromCameras = Interop.Native.Flag(TapHeadingFromCameras),
            HoldToStraighten = s.HoldToStraighten,
            StraightenOnReturn = s.StraightenOnReturn,
            Multiview = s.Multiview,
            Msaa = (byte)Msaa,
            MaxAnisotropy = (byte)Math.Clamp(MaxAnisotropy, 1, 255),
            Distortion = s.Distortion,
            LateLatchMs = s.LateLatchMs,
            EyeSeparationMode = s.EyeSeparationMode,
            EyeSeparationMm = s.EyeSeparationMm,
            CalibratedEyeHeight = CalibratedEyeHeight,
            DisplayWidth = DisplayMode.HasValue ? (uint)DisplayMode.Value.Width : 0,
            DisplayHeight = DisplayMode.HasValue ? (uint)DisplayMode.Value.Height : 0,
            DisplayHz = DisplayHz ?? 0f,
            QueueBytes = (ulong)Math.Max(0, QueueBytes),
            OutputFolder = outputFolder,
            OutputFolderLen = (uint)outputFolderLen,
            RecordName = record,
            RecordNameLen = (uint)recordLen,
            RecordMinutes = RecordMinutes.HasValue ? (float)RecordMinutes.Value : 0f,
            RecordRoomEvery = (uint)Math.Max(0, RecordRoomEvery),
            InterfaceFont = InterfaceFont?.Handle ?? 0UL,
            ControllerUse = Enum.IsDefined(ControllerUse) ? (uint)ControllerUse : throw new ArgumentOutOfRangeException(nameof(ControllerUse), "ControllerUse is Tracked or InputsOnly."),
        };
    }
}
