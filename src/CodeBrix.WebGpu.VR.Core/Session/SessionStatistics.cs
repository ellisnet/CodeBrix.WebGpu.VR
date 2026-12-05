using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The session's statistics block, read on demand (<see cref="VrSession.Statistics"/>). Times in milliseconds.
/// The GPU time of each stage of a frame is in <see cref="PassMs"/> (and its named properties). Particles and glows have
/// no fields here; particle systems and wave fields publish their own state.
/// </summary>
public sealed class SessionStatistics
{
    internal unsafe SessionStatistics(in Interop.NStatistics n)
    {
        Frames = n.Frames;
        MissedFrames = n.MissedFrames;
        GpuMsLast = n.GpuMsLast;
        GpuMsMean = n.GpuMsMean;
        GpuMsMax = n.GpuMsMax;
        RenderScale = n.RenderScale;
        RenderScaleLowest = n.RenderScaleLowest;
        CpuApplyMs = n.CpuApplyMs;
        CpuUpdateMs = n.CpuUpdateMs;
        CpuRecordMs = n.CpuRecordMs;
        var pass = new float[8];
        fixed (float* p = n.PassMs)
        {
            for (int i = 0; i < 8; i++)
            {
                pass[i] = p[i];
            }
        }

        PassMs = pass;
        CommandsApplied = n.CommandsApplied;
        BatchesWaiting = n.BatchesWaiting;
        QueueBytesUsed = n.QueueBytesUsed;
        UploadBytesLastSecond = n.UploadBytesLastSecond;
        ModelInstances = n.ModelsInstances;
        ModelsDrawn = n.ModelsDrawn;
        ModelsCulled = n.ModelsCulled;
        ModelsTooFar = n.ModelsTooFar;
        ModelsLodNear = n.ModelsLodNear;
        ModelsLodFar = n.ModelsLodFar;
        ModelsAnimated = n.ModelsAnimated;
        ModelDrawCallsPerEye = n.ModelsDrawCallsPerEye;
        ModelTrianglesPerEye = n.ModelsTrianglesPerEye;
        ModelCpuPrepareMs = n.ModelsCpuPrepareMs;
        ModelCpuRecordMs = n.ModelsCpuRecordMs;
        Panels = n.PanelsCount;
        PanelTextureBytes = n.PanelsTextureBytes;
        DrawingsRendered = n.DrawingsRendered;
        DrawingsGpuMs = n.DrawingsGpuMs;
        WaterCaptures = n.WaterCaptures;
        WaterSurfaces = n.WaterSurfaces;
        WaterVertices = n.WaterVertices;
        WaterCaptureWidth = n.WaterCaptureWidth;
        WaterCaptureHeight = n.WaterCaptureHeight;
        WaterLocalLights = n.WaterLocalLights;
        Drawings = n.DrawingsCount;
        DrawingsAttached = n.DrawingsAttached;
        DrawingsCpuMs = n.DrawingsCpuMs;
        DrawingsRedrawsTotal = n.DrawingsRedrawsTotal;
        DrawingTextureBytes = n.DrawingsTextureBytes;
        MissedFramesLoading = n.MissedFramesLoading;
        LoadingPhase = (LoadingPhase)n.LoadingPhase;
        PassTimesMeasured = (n.PassFlags & 1) != 0;
        EyesInOnePass = (n.PassFlags & 2) != 0;
        PassFrame = n.PassFrame;
    }

    /// <summary>Frames run.</summary>
    public ulong Frames { get; }

    /// <summary>
    /// Frames that reached the display at least one refresh late, after the live session's warm-up (each late frame
    /// counts once, however many refreshes it was late; despite the name, this is not a count of refreshes); always 0
    /// in a headless session.
    /// </summary>
    public ulong MissedFrames { get; }

    /// <summary>
    /// GPU time of the eye passes (the scene and the application's panels, both eyes), the newest measurement in
    /// milliseconds (0 when not measured: a headless session measures only with <see cref="HeadlessOptions.GpuTiming"/>;
    /// measurements arrive a frame or two after their frame).
    /// </summary>
    public float GpuMsLast { get; }

    /// <summary>Mean GPU time of the last second.</summary>
    public float GpuMsMean { get; }

    /// <summary>Largest GPU time of the last second.</summary>
    public float GpuMsMax { get; }

    /// <summary>The render scale now.</summary>
    public float RenderScale { get; }

    /// <summary>The lowest render scale so far.</summary>
    public float RenderScaleLowest { get; }

    /// <summary>CPU time applying commands in the last frame.</summary>
    public float CpuApplyMs { get; }

    /// <summary>CPU time of the last frame's update.</summary>
    public float CpuUpdateMs { get; }

    /// <summary>CPU time recording the last frame's rendering.</summary>
    public float CpuRecordMs { get; }

    /// <summary>
    /// The GPU time of each STAGE of a frame (<see cref="PassFrame"/>; they come back from the GPU a few frames late),
    /// milliseconds, in this order: 0 the left eye's scene pass - or BOTH eyes when they were drawn in one pass
    /// (<see cref="EyesInOnePass"/>: one pass cannot be split by eye) -, 1 the right eye's (0 in one pass), 2 the lens
    /// correction, 3 the work before the eyes (shadow maps, particle and wave steps, sprite canvases, animated textures),
    /// 4 the panels and 2D drawings (the drawings' redraws and the panels' passes of their own after the scene's own
    /// passes), 5 the water's capture of the eye picture, 6 the HDR tone pass and bloom, 7 the library's interface
    /// (controllers, plate, menu, fade, loading display). A stage that did not run is 0; all are 0 until
    /// <see cref="PassTimesMeasured"/> (a headless session measures only with <see cref="HeadlessOptions.GpuTiming"/>).
    /// The named properties (<see cref="LeftEyeMs"/>, ...) read the same values.
    /// </summary>
    public IReadOnlyList<float> PassMs { get; }

    /// <summary>The stage times are measured (the device writes GPU timestamps).</summary>
    public bool PassTimesMeasured { get; }

    /// <summary>The eyes of <see cref="PassFrame"/> were drawn in ONE pass (multiview): <see cref="LeftEyeMs"/> is both
    /// eyes and <see cref="RightEyeMs"/> is 0.</summary>
    public bool EyesInOnePass { get; }

    /// <summary>The frame the stage times were measured in.</summary>
    public ulong PassFrame { get; }

    /// <summary>The left eye's scene pass (both eyes when <see cref="EyesInOnePass"/>), GPU milliseconds.</summary>
    public float LeftEyeMs => PassMs[0];

    /// <summary>The right eye's scene pass (0 when <see cref="EyesInOnePass"/>), GPU milliseconds.</summary>
    public float RightEyeMs => PassMs[1];

    /// <summary>The display's lens correction, GPU milliseconds (live sessions).</summary>
    public float LensCorrectionMs => PassMs[2];

    /// <summary>The frame's work before the eyes (shadow maps, particle and wave steps, sprite canvases, animated
    /// textures), GPU milliseconds.</summary>
    public float BeforeEyesMs => PassMs[3];

    /// <summary>The 2D drawings' redraws and the panels' own passes, GPU milliseconds.</summary>
    public float PanelsMs => PassMs[4];

    /// <summary>The water's capture of the eye picture, GPU milliseconds.</summary>
    public float WaterCaptureMs => PassMs[5];

    /// <summary>The HDR path's tone pass and bloom, GPU milliseconds.</summary>
    public float ToneAndBloomMs => PassMs[6];

    /// <summary>The library's interface (controllers, activation plate, menu, fade, loading display), GPU
    /// milliseconds.</summary>
    public float InterfaceMs => PassMs[7];

    /// <summary>Of <see cref="MissedFrames"/>, the frames that came late while the loading display was up (they do not
    /// show on its uniform field: <see cref="SessionLoading"/>).</summary>
    public ulong MissedFramesLoading { get; }

    /// <summary>The loading display's phase now.</summary>
    public LoadingPhase LoadingPhase { get; }

    /// <summary>Commands applied in the last frame.</summary>
    public uint CommandsApplied { get; }

    /// <summary>Committed batches waiting.</summary>
    public uint BatchesWaiting { get; }

    /// <summary>Bytes of command data waiting.</summary>
    public ulong QueueBytesUsed { get; }

    /// <summary>Bytes uploaded to the GPU in the last second.</summary>
    public ulong UploadBytesLastSecond { get; }

    /// <summary>Model instances in the scene (a level-of-detail instance counts once).</summary>
    public uint ModelInstances { get; }

    /// <summary>Model instances drawn.</summary>
    public uint ModelsDrawn { get; }

    /// <summary>Model instances culled.</summary>
    public uint ModelsCulled { get; }

    /// <summary>Model instances beyond the draw distance.</summary>
    public uint ModelsTooFar { get; }

    /// <summary>Levels of detail drawn near.</summary>
    public uint ModelsLodNear { get; }

    /// <summary>Levels of detail drawn far.</summary>
    public uint ModelsLodFar { get; }

    /// <summary>Animated model instances.</summary>
    public uint ModelsAnimated { get; }

    /// <summary>Model draw calls per eye.</summary>
    public uint ModelDrawCallsPerEye { get; }

    /// <summary>Model triangles per eye.</summary>
    public ulong ModelTrianglesPerEye { get; }

    /// <summary>CPU time preparing the models.</summary>
    public float ModelCpuPrepareMs { get; }

    /// <summary>CPU time recording the models.</summary>
    public float ModelCpuRecordMs { get; }

    /// <summary>Panels alive.</summary>
    public uint Panels { get; }

    /// <summary>Bytes of the panels' pictures.</summary>
    public ulong PanelTextureBytes { get; }

    /// <summary>
    /// 2D drawings drawn into their panels' textures in the last frame: 0 in a frame in which no shown drawing changed
    /// (a still or paused drawing costs nothing per frame).
    /// </summary>
    public uint DrawingsRendered { get; }

    /// <summary>
    /// GPU time of the 2D redraws of the newest frame that had any and whose timing has come back, milliseconds (0
    /// before the first, or where the GPU cannot time its work).
    /// </summary>
    public float DrawingsGpuMs { get; }

    /// <summary>2D drawings alive in the session.</summary>
    public uint Drawings { get; }

    /// <summary>Panels showing 2D drawings.</summary>
    public uint DrawingsAttached { get; }

    /// <summary>CPU time recording the last frame's 2D redraws, milliseconds.</summary>
    public float DrawingsCpuMs { get; }

    /// <summary>2D redraws since the session opened.</summary>
    public ulong DrawingsRedrawsTotal { get; }

    /// <summary>Bytes of the panel textures the 2D drawings are drawn into.</summary>
    public ulong DrawingTextureBytes { get; }

    /// <summary>Captures of the eyes' pictures for the water in the last frame: 2 while water is drawn (one per eye), else 0.</summary>
    public uint WaterCaptures { get; }

    /// <summary>Water surfaces in the scene in the last frame.</summary>
    public uint WaterSurfaces { get; }

    /// <summary>The drawn water surfaces' vertices in the last frame, per eye.</summary>
    public ulong WaterVertices { get; }

    /// <summary>The width in pixels of the last frame's water capture (the eye pass's size; 0 without water).</summary>
    public uint WaterCaptureWidth { get; }

    /// <summary>The height in pixels of the last frame's water capture (0 without water).</summary>
    public uint WaterCaptureHeight { get; }

    /// <summary>The local lights whose highlights the last drawn water surface used.</summary>
    public uint WaterLocalLights { get; }

    /// <summary>The water's numbers as source A's <see cref="Graphics.WaterRenderStats"/> (vertices per eye).</summary>
    public Graphics.WaterRenderStats Water => new Graphics.WaterRenderStats
    {
        Captures = (int)WaterCaptures,
        Surfaces = (int)WaterSurfaces,
        Vertices = (long)WaterVertices,
        CaptureWidth = (int)WaterCaptureWidth,
        CaptureHeight = (int)WaterCaptureHeight,
        LocalLights = (int)WaterLocalLights,
    };
}
