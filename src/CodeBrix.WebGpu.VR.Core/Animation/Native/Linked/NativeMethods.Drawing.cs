using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The 2D drawing functions of the C interface (ABI 1.3): panels showing drawings (#103), drawings and their clocks
/// (#105-#108), drawing fonts (#105a), resources (#105b, #105c), live pictures (#105d-#105f), renders (#109), text
/// (#110), geometry (#111), SVG facts (#113a) and part bounds (#113b), Lottie warnings (#115a), picture edge detail (#120a), ownership maps (#121) and the 2D object counts for leak checks (#121a). The binary requests and answers of #109-#111 and #121 are
/// specified in hmd-native-tools/specs/drawing-services-format.md.
/// </summary>
internal static unsafe partial class NativeMethods
{
    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_drawing_attach(SessionSafeHandle s, ulong panel, NDrawingAttach* attach, byte* names, uint namesLen, float* dashes, uint dashCount, byte* refractions, ulong refractionsLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_stereo_state(SessionSafeHandle s, ulong panel, NStereoState* state);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_create(SessionSafeHandle s, ulong* drawing);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_font_create(byte* bytes, uint len, byte* name, uint nameLen, NFontVariation* variations, uint variationCount, ulong* font);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_resource_set(NDrawingResource* resource, byte* data, ulong len, ulong* fonts, uint fontCount, byte* family, uint familyLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_resource_release(uint kind, ulong id);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_debug_counts(NDrawingCounts* counts);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_live_set(SessionSafeHandle s, ulong id, uint width, uint height, byte* rgba, ulong len);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_live_write(SessionSafeHandle s, ulong id, NPixelRect* region, byte* rgba, ulong len);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_live_release(SessionSafeHandle s, ulong id);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_scene_set(SessionSafeHandle s, ulong drawing, byte* cbds, ulong len, ulong* fonts, uint fontCount);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_clock_set(SessionSafeHandle s, ulong drawing, NDrawingClock* clock);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_clock_read(SessionSafeHandle s, ulong drawing, NDrawingClockState* state);

    /// <summary>#109 with a session (its GPU renders).</summary>
    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_render(SessionSafeHandle s, byte* cbds, ulong len, ulong* fonts, uint fontCount, NDrawingRender* render, byte* layer, uint layerLen, byte* output, ulong cap);

    /// <summary>#109 without a session (the library's own GPU renders).</summary>
    [LibraryImport(Library, EntryPoint = "cbhmd_drawing_render")]
    internal static partial int cbhmd_drawing_render_alone(nint s, byte* cbds, ulong len, ulong* fonts, uint fontCount, NDrawingRender* render, byte* layer, uint layerLen, byte* output, ulong cap);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_text(byte* request, uint len, byte* output, uint cap, uint* outputLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_geometry(byte* request, uint len, byte* output, uint cap, uint* outputLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_svg_info(byte* request, uint len, byte* output, uint cap, uint* outputLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_svg_part_bounds(byte* cbds, ulong len, ulong* fonts, uint fontCount, uint element, byte* part, uint partLen, float* output, byte* found);

    [LibraryImport(Library)]
    internal static partial int cbhmd_lottie_warnings(byte* json, uint len, uint maxRepeaterCopies, byte drawSolidLayers, byte* output, uint cap, uint* outputLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_detail_from_edges(byte* rgba, ulong len, uint width, uint height, float smoothing, float fullDetailPercentile, float* output, ulong cap);

    [LibraryImport(Library)]
    internal static partial int cbhmd_drawing_ownership_map(byte* cbds, ulong len, ulong* fonts, uint fontCount, byte* layer, uint layerLen, uint width, uint height, byte* output, uint cap, uint* outputLen);
}

/// <summary>CbhmdDrawingLook (64 bytes): how a drawing looks on one panel.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingLook
{
    public byte IncludeBackground;
    public byte Effects;
    public byte HasLineFill;
    public byte RefractionLayer;
    public uint Blend;
    public float Opacity;
    public uint Paint;
    public float LineWidth;
    public uint LineCap;
    public uint LineJoin;
    public float LineMiterLimit;
    public uint LineWidthMode;
    public uint LineColor;
    public uint LineFill;
    public uint AuthoredOffset;
    public uint AuthoredLen;
    public float LineDashOffset;
    public uint LineDashFirst;
    public uint LineDashCount;
}

/// <summary>CbhmdDrawingAttach (input; 224 bytes): what a panel shows of drawings (ABI 1.5-1.6: stereo panels).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingAttach
{
    public uint Size;
    public uint Width;
    public ulong Drawing;
    public ulong Second;
    public uint Height;
    public uint WipeEdge;
    public float WipeProgress;
    public float WipeAngle;
    public NVec2 WipeCenter;
    public float WipeSoftness;
    public uint Pad;
    public NDrawingLook Look;
    public NDrawingLook SecondLook;
    public ulong Right;
    public ulong RightSecond;
    public uint Stereo;
    public uint Flags;
    public float EyeSeparation;
    public float ViewingDistance;
    public float MaxDisparityDeg;
    public uint Pad2;
}

/// <summary>CbhmdStereoState (output; 48 bytes): what a panel's stereo shift was last drawn with.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NStereoState
{
    public uint Size;
    public uint Limited;
    public ulong Frame;
    public float Requested;
    public float Applied;
    public float BehindDeg;
    public float FrontDeg;
    public float ViewingDistance;
    public float EyeSeparation;
    public float MetresPerUnit;
    public float MaxDisparityDeg;
}

/// <summary>CbhmdDrawingClock (input; 56 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingClock
{
    public uint Size;
    public uint Mask;
    public double Time;
    public double Speed;
    public double MaxStep;
    public double Duration;
    public double FramesPerSecond;
    public byte Playing;
    public byte Looping;
    public byte Pad0;
    public byte Pad1;
    public uint Pad2;
}

/// <summary>CbhmdDrawingClockState (output; 32 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingClockState
{
    public uint Size;
    public uint Flags;
    public double Time;
    public ulong Frame;
    public ulong Redraws;
}

/// <summary>CbhmdDrawingRender (input; 24 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingRender
{
    public uint Size;
    public uint Width;
    public uint Height;
    public uint What;
    public uint Meaning;
    public byte IncludeBackground;
    public byte SafeAreaOverlay;
    public byte DebugOverlay;
    public byte Pad;
}

/// <summary>CbhmdDrawingResource (input; 40 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingResource
{
    public uint Size;
    public uint Kind;
    public ulong Id;
    public uint Flags;
    public uint Width;
    public uint Height;
    public uint SvgFeatures;
    public uint LottieMaxRepeaterCopies;
    public byte LottieDrawSolidLayers;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
}

/// <summary>CbhmdDrawingCounts (56 bytes): the process's 2D objects held natively now (#121a).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDrawingCounts
{
    public uint Size;
    public uint Pad;
    public ulong DrawingsAlive;
    public ulong BoundPartsAlive;
    public ulong BoundPartsLeaked;
    public ulong DrawingFonts;
    public ulong Resources;
    public byte ServiceGpu;
    public byte Pad1, Pad2, Pad3, Pad4, Pad5, Pad6, Pad7;
}
