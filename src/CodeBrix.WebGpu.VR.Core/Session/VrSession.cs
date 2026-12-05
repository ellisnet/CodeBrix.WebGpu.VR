using System;
using System.Collections.Generic;
using System.Drawing;
using System.Text;
using System.Threading;
using CodeBrix.WebGpu.VR.Interop;
using CodeBrix.WebGpu.VR.Profiles;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A VR session: the headset a profile describes (<see cref="Open"/>), or the same library with no device opened
/// (<see cref="OpenHeadless"/>, for tests and offscreen reviews).
/// </summary>
/// <remarks>
/// <para>
/// "C# describes, Rust renders": the native library's render thread draws every frame from the state it has; the
/// application describes changes (commands, grouped atomically with <see cref="Batch"/>) and reads what happened
/// (<see cref="TryWaitFrame"/>, <see cref="LatestFrame"/>, <see cref="PollEvents"/>, <see cref="Statistics"/>). The
/// application is never on the frame path: a slow or paused update (a garbage collection, a loading hitch) costs it
/// a late update, never a missed refresh. Nothing is ever called back.
/// </para>
/// <code>
/// using VrSession vr = VrSession.Open(profile, new SessionOptions());
/// while (running)
/// {
///     FrameInput input = vr.WaitFrame(TimeSpan.FromMilliseconds(100));
///     foreach (VrEvent e in vr.DrainEvents()) { /* ... */ }
///     using (vr.Batch()) { /* this frame's changes, applied together */ }
/// }
/// </code>
/// <para>
/// Threads and lifetimes: every member may be called from any thread; commands from one thread keep their order;
/// a batch belongs to the thread that opened it. One live session per process (one headset); headless sessions are
/// not limited. <see cref="Dispose"/> (or <see cref="Close"/>) ends the session cleanly - a live one closes the
/// display, stops tracking and releases the devices - and is idempotent; a session never disposed is closed by its
/// handle's finalizer. After the close every member that needs the native session throws
/// <see cref="ObjectDisposedException"/>, and every <see cref="Panel"/> of the session is gone.
/// </para>
/// </remarks>
public sealed partial class VrSession : IDisposable
{
    private readonly SessionSafeHandle handle;
    private readonly object closing = new object();
    private IReadOnlyList<VrEvent> closingEvents = Array.Empty<VrEvent>();
    private long lastFrame;
    private readonly Dictionary<ulong, Graphics.AnimationPlayer> players = new Dictionary<ulong, Graphics.AnimationPlayer>();
    private readonly HashSet<Graphics.GraphicsResource> tracked = new HashSet<Graphics.GraphicsResource>(ReferenceEqualityComparer.Instance);
    private readonly Dictionary<ulong, WeakReference<Panel>> panelsByHandle = new Dictionary<ulong, WeakReference<Panel>>();

    private VrSession(SessionSafeHandle handle, bool headless, float calibratedEyeHeight)
    {
        this.handle = handle;
        IsHeadless = headless;
        Panels = new SessionPanels(this);
        Menu = new SessionMenu(this);
        Activation = new SessionActivation(this);
        PlaySpace = new SessionPlaySpace(this, calibratedEyeHeight);
        Locomotion = new SessionLocomotion(this);
        Graphics = new Graphics.GraphicsContext(this);
        Scene = new Graphics.Scene(this);
        Loading = new SessionLoading(this);
    }

    /// <summary>The loading display: a calm field shown while the application loads at full speed, warmed and faded out
    /// once everything is ready.</summary>
    public SessionLoading Loading { get; }

    private Graphics.Text.Font interfaceFont;

    /// <summary>
    /// The font of the library's OWN text - the controllers' activation plate, refusal hints, connection messages, the
    /// hold-MENU menu, the hold ring's words and the loading line (a command; null, the default: the built-in dot font,
    /// which also stays in use until the command is applied). Layout follows the real text in that font: the plate's
    /// letters keep their size (shrunk to at most three quarters where the font's text is wider than the dot font's, so
    /// the plate keeps its place), the menu's entries and title are filled by measuring.
    /// </summary>
    public Graphics.Text.Font InterfaceFont
    {
        get => interfaceFont;
        set
        {
            NativeCall.Check(NativeMethods.cbhmd_interface_font_set(handle, value?.Handle ?? 1UL), "Setting the font of the library's own text");
            interfaceFont = value;
        }
    }

    /// <summary>
    /// Makes the session's graphics resources: models loaded from glTF, meshes, materials, textures, text textures,
    /// grounds (source A's <c>GraphicsContext</c> factory names).
    /// </summary>
    public Graphics.GraphicsContext Graphics { get; }

    /// <summary>
    /// The session's retained 3D scene: lighting, sky, fog, ground, fade, tone mapping, render quality, the comfort
    /// vignette, mesh instances and levels of detail. Instances of models are made by
    /// <see cref="Graphics.Model.CreateInstance()"/>.
    /// </summary>
    public Graphics.Scene Scene { get; }

    /// <summary>Whether this is a headless session.</summary>
    public bool IsHeadless { get; }

    /// <summary>Makes panels: flat pictures in the world, in front of the head or on a controller.</summary>
    public SessionPanels Panels { get; }

    /// <summary>The library's hold-MENU menu: its entries, title, hint, whether it opens.</summary>
    public SessionMenu Menu { get; }

    /// <summary>What the library shows of the controllers' activation flow, and REALIGN.</summary>
    public SessionActivation Activation { get; }

    /// <summary>Where the tracked room sits in the world; recentring and teleporting.</summary>
    public SessionPlaySpace PlaySpace { get; }

    /// <summary>Native thumbstick locomotion and its walk area.</summary>
    public SessionLocomotion Locomotion { get; }

    /// <summary>The native session (the marshaller holds a reference during each call).</summary>
    internal SessionSafeHandle Native => handle;

    /// <summary>Whether the session has been closed (by this object).</summary>
    internal bool IsClosed => handle.IsClosed;

    /// <summary>
    /// Opens the headset <paramref name="profile"/> describes: display (lease, mode, lens correction), head
    /// tracking, controllers, wear sensor and buttons. Returns once the display is up and tracking has started.
    /// </summary>
    /// <param name="profile">The headset profile; its text goes to the native library unchanged.</param>
    /// <param name="options">How to open it (null: the defaults).</param>
    /// <returns>The session.</returns>
    /// <exception cref="VrException">The headset could not be opened (<see cref="VrStatus.Device"/>, with the
    /// reason), the profile is not valid (<see cref="VrStatus.Profile"/>), a live session is already open
    /// (<see cref="VrStatus.WrongState"/>), or an option is out of range.</exception>
    public static unsafe VrSession Open(HeadsetProfile profile, SessionOptions options)
    {
        ArgumentNullException.ThrowIfNull(profile);
        options ??= new SessionOptions();
        NativeLibraryLoader.EnsureLoaded();
        byte[] json = Encoding.UTF8.GetBytes(profile.Json);
        byte[] folder = options.OutputFolder != null ? Encoding.UTF8.GetBytes(options.OutputFolder) : Array.Empty<byte>();
        byte[] record = options.Record != null ? Encoding.UTF8.GetBytes(options.Record) : Array.Empty<byte>();
        byte[] line = Encoding.UTF8.GetBytes(options.Loading?.Text ?? string.Empty);
        SessionSafeHandle session;
        fixed (byte* j = json)
        fixed (byte* f = folder)
        fixed (byte* r = record)
        fixed (byte* l = line)
        {
            NSessionOptions n = options.ToNative(f, folder.Length, r, record.Length);
            NLoadingOptions loading = options.Loading?.ToNative(l, line.Length) ?? default;
            n.LoadingAtStart = options.Loading != null ? &loading : null;
            NativeCall.Check(NativeMethods.cbhmd_session_open(&n, j, (uint)json.Length, out session), "Opening the headset");
        }

        return new VrSession(session, false, options.CalibratedEyeHeight) { interfaceFont = options.InterfaceFont };
    }

    /// <summary>
    /// Opens a headless session: the same library with nothing of a headset opened; each <see cref="Step"/> runs one
    /// simulated frame.
    /// </summary>
    /// <param name="options">How to open it (null: the defaults: no GPU, synthetic optics).</param>
    /// <param name="profile">The headset it stands in for (null: the library's built-in synthetic headset).</param>
    /// <returns>The session.</returns>
    /// <exception cref="VrException">The profile is not valid, no GPU could be opened when one was asked for, the
    /// profile's optics are not available, or an option is out of range.</exception>
    public static unsafe VrSession OpenHeadless(HeadlessOptions options, HeadsetProfile profile = null)
    {
        options ??= new HeadlessOptions();
        SessionOptions baseOptions = options.Base ?? new SessionOptions();
        NativeLibraryLoader.EnsureLoaded();
        byte[] json = profile != null ? Encoding.UTF8.GetBytes(profile.Json) : Array.Empty<byte>();
        byte[] folder = baseOptions.OutputFolder != null ? Encoding.UTF8.GetBytes(baseOptions.OutputFolder) : Array.Empty<byte>();
        byte[] line = Encoding.UTF8.GetBytes(baseOptions.Loading?.Text ?? string.Empty);
        SessionSafeHandle session;
        fixed (byte* j = json)
        fixed (byte* f = folder)
        fixed (byte* l = line)
        {
            NSessionOptions b = baseOptions.ToNative(f, folder.Length, null, 0);
            NLoadingOptions loading = baseOptions.Loading?.ToNative(l, line.Length) ?? default;
            b.LoadingAtStart = baseOptions.Loading != null ? &loading : null;
            var n = new NHeadlessOptions
            {
                Size = (uint)sizeof(NHeadlessOptions),
                Gpu = Interop.Native.Flag(options.Gpu),
                GpuTiming = Interop.Native.Flag(options.GpuTiming),
                EyeWidth = options.EyeSize.HasValue ? (uint)options.EyeSize.Value.Width : 0,
                EyeHeight = options.EyeSize.HasValue ? (uint)options.EyeSize.Value.Height : 0,
                RenderScale = options.RenderScale,
                FrameRate = options.FrameRate,
                Optics = (uint)options.Optics,
                Base = &b,
            };
            NativeCall.Check(NativeMethods.cbhmd_session_open_headless(&n, j, (uint)json.Length, out session), "Opening a headless session");
        }

        return new VrSession(session, true, baseOptions.CalibratedEyeHeight) { interfaceFont = baseOptions.InterfaceFont };
    }

    /// <summary>
    /// The session's state (a failed session says why in <see cref="FailureReason"/>; <see cref="VrSessionState.Closed"/>
    /// once disposed).
    /// </summary>
    public VrSessionState State
    {
        get
        {
            if (handle.IsClosed)
            {
                return VrSessionState.Closed;
            }

            ReadState(out VrSessionState state, out _);
            return state;
        }
    }

    /// <summary>Why the session failed (empty unless <see cref="State"/> is <see cref="VrSessionState.Failed"/>).</summary>
    public string FailureReason
    {
        get
        {
            if (handle.IsClosed)
            {
                return string.Empty;
            }

            ReadState(out _, out string reason);
            return reason;
        }
    }

    /// <summary>Facts about the session (headset and profile names, GPU, display, eye texture size, ABI version).</summary>
    public unsafe VrSessionInfo Info
    {
        get
        {
            var n = new NSessionInfo { Size = (uint)sizeof(NSessionInfo) };
            NativeCall.Check(NativeMethods.cbhmd_session_info(handle, &n), "Reading the session's facts");
            return new VrSessionInfo(
                NativeCall.FixedText(n.HeadsetName, 64),
                NativeCall.FixedText(n.ProfileName, 64),
                NativeCall.FixedText(n.GpuName, 128),
                new Size((int)n.DisplayWidth, (int)n.DisplayHeight),
                n.DisplayHz,
                new Size((int)n.EyeTextureWidth, (int)n.EyeTextureHeight),
                n.Multiview != 0,
                n.Headless != 0,
                n.AbiVersion);
        }
    }

    /// <summary>The settings in force (read from the native session).</summary>
    public unsafe RuntimeSettings Settings
    {
        get
        {
            var n = new NRuntimeSettings { Size = (uint)sizeof(NRuntimeSettings) };
            NativeCall.Check(NativeMethods.cbhmd_settings_get(handle, &n), "Reading the settings");
            return RuntimeSettings.FromNative(n);
        }
    }

    /// <summary>
    /// Changes the settings while the session runs (a command). This build changes the eye separation and
    /// recentring on put-on; any other difference throws <see cref="VrException"/> with
    /// <see cref="VrStatus.Unsupported"/>.
    /// </summary>
    /// <param name="settings">The settings wanted.</param>
    public unsafe void ApplySettings(RuntimeSettings settings)
    {
        ArgumentNullException.ThrowIfNull(settings);
        NRuntimeSettings n = settings.ToNative();
        NativeCall.Check(NativeMethods.cbhmd_settings_set(handle, &n), "Changing the settings");
    }

    /// <summary>The statistics block (read on demand).</summary>
    public unsafe SessionStatistics Statistics
    {
        get
        {
            var n = new NStatistics { Size = (uint)sizeof(NStatistics) };
            NativeCall.Check(NativeMethods.cbhmd_statistics_get(handle, &n), "Reading the statistics");
            return new SessionStatistics(n);
        }
    }

    /// <summary>
    /// Opens an atomic batch on the calling thread: every command until the returned object is disposed (on the
    /// same thread) is applied together, in one frame. Batches nest; only the outermost one's end publishes.
    /// </summary>
    /// <returns>The batch; dispose it to commit.</returns>
    public IDisposable Batch()
    {
        NativeCall.Check(NativeMethods.cbhmd_batch_begin(handle), "Opening a batch");
        batchDepth++;
        return new BatchScope(this);
    }

    // The batches this thread has open (an outermost batch's end sends the 2D drawings' changes inside it)
    [ThreadStatic]
    private static int batchDepth;

    // The 2D drawing layer (Animation/Native/Linked, compiled with the 2D contract) implements these: the changes of
    //  the drawings shown on this session's panels that wait are sent (at the end of an outermost batch, before a
    //  headless step, when events are dispatched), playback controllers follow their drawings' native clocks, and a
    //  drawing's events go to the panels that show it. Without the 2D contract they compile to nothing.
    partial void FlushDrawings();

    partial void SyncDrawingClocks();

    partial void DispatchDrawingEvent(VrEvent e);

    /// <summary>
    /// The newest frame, or null before the first one.
    /// </summary>
    public unsafe FrameInput LatestFrame
    {
        get
        {
            var n = new NFrame { Size = (uint)sizeof(NFrame) };
            int status = NativeMethods.cbhmd_frame_latest(handle, &n);
            if (status == (int)VrStatus.NotFound)
            {
                return null;
            }

            NativeCall.Check(status, "Reading the newest frame");
            return new FrameInput(n);
        }
    }

    /// <summary>
    /// Waits for a frame newer than the last one this session returned (from this method, <see cref="WaitFrame"/>
    /// or <see cref="Step"/>), at most <paramref name="timeout"/>. A headless session makes frames only in its
    /// steps: it answers at once.
    /// </summary>
    /// <param name="timeout">The longest wait.</param>
    /// <param name="frame">The newest frame, or null on time-out.</param>
    /// <returns>True when a newer frame arrived.</returns>
    public unsafe bool TryWaitFrame(TimeSpan timeout, out FrameInput frame)
    {
        uint ms = (uint)Math.Clamp(timeout.TotalMilliseconds, 0, uint.MaxValue);
        var n = new NFrame { Size = (uint)sizeof(NFrame) };
        if (!NativeCall.Check(NativeMethods.cbhmd_frame_wait(handle, (ulong)Interlocked.Read(ref lastFrame), ms, &n), "Waiting for a frame"))
        {
            frame = null;
            return false;
        }

        frame = new FrameInput(n);
        Interlocked.Exchange(ref lastFrame, (long)frame.Frame);
        return true;
    }

    /// <summary>
    /// As <see cref="TryWaitFrame"/>, throwing on time-out.
    /// </summary>
    /// <param name="timeout">The longest wait.</param>
    /// <returns>The newest frame.</returns>
    /// <exception cref="TimeoutException">No newer frame arrived in time.</exception>
    public FrameInput WaitFrame(TimeSpan timeout)
    {
        if (!TryWaitFrame(timeout, out FrameInput frame))
        {
            throw new TimeoutException("No new VR frame within " + timeout.TotalMilliseconds + " ms.");
        }

        return frame;
    }

    /// <summary>
    /// Takes up to <c>into.Length</c> events from the queue, oldest first.
    /// </summary>
    /// <param name="into">Where they go.</param>
    /// <returns>How many were taken.</returns>
    public unsafe int PollEvents(Span<VrEvent> into)
    {
        if (into.Length == 0)
        {
            return 0;
        }

        var buffer = new NEvent[Math.Min(into.Length, 256)];
        int total = 0;
        while (total < into.Length)
        {
            uint want = (uint)Math.Min(buffer.Length, into.Length - total);
            uint count;
            fixed (NEvent* b = buffer)
            {
                NativeCall.Check(NativeMethods.cbhmd_events_poll(handle, b, want, &count), "Reading the events");
            }

            for (int i = 0; i < count; i++)
            {
                into[total + i] = new VrEvent(buffer[i]);
            }

            total += (int)count;
            if (count < want)
            {
                break;
            }
        }

        return total;
    }

    /// <summary>
    /// Takes every event waiting in the queue, oldest first.
    /// </summary>
    /// <returns>The events.</returns>
    public IReadOnlyList<VrEvent> DrainEvents()
    {
        var all = new List<VrEvent>();
        var chunk = new VrEvent[256];
        int n;
        do
        {
            n = PollEvents(chunk);
            for (int i = 0; i < n; i++)
            {
                all.Add(chunk[i]);
            }
        }
        while (n == chunk.Length);

        return all;
    }

    /// <summary>
    /// Headless only: runs one simulated frame with the scripted head and controllers (commands, the library's input
    /// processing, activation flow and menu, locomotion, rendering with a GPU) and returns its snapshot.
    /// </summary>
    /// <param name="frame">The scripted head and controllers.</param>
    /// <returns>The frame's snapshot.</returns>
    /// <exception cref="InvalidOperationException">The session is not headless.</exception>
    public unsafe FrameInput Step(ScriptedFrame frame)
    {
        ArgumentNullException.ThrowIfNull(frame);
        if (!IsHeadless)
        {
            throw new InvalidOperationException("Only a headless session is stepped; a live session runs its own frames.");
        }

        FlushDrawings();
        NScriptedFrame s = frame.ToNative();
        var n = new NFrame { Size = (uint)sizeof(NFrame) };
        NativeCall.Check(NativeMethods.cbhmd_headless_step(handle, &s, &n), "Stepping the headless session");
        var input = new FrameInput(n);
        Interlocked.Exchange(ref lastFrame, (long)input.Frame);
        return input;
    }

    /// <summary>
    /// A copy of the last rendered eye image(s), RGBA8. Slow (waits for the GPU); for tests and reviews. Headless
    /// sessions with a GPU only (a live session: <see cref="VrStatus.Unsupported"/>).
    /// </summary>
    /// <param name="eyes">Which.</param>
    /// <returns>The picture.</returns>
    public unsafe RgbaImage CaptureEyes(EyeSelection eyes)
    {
        uint width = 0;
        uint height = 0;
        int status = NativeMethods.cbhmd_capture_eyes(handle, (uint)eyes, null, 0, &width, &height);
        if (status != (int)VrStatus.BufferTooSmall)
        {
            NativeCall.Check(status, "Capturing the eye images");
        }

        byte[] pixels = new byte[(long)width * height * 4];
        fixed (byte* p = pixels)
        {
            NativeCall.Check(NativeMethods.cbhmd_capture_eyes(handle, (uint)eyes, p, (ulong)pixels.Length, &width, &height), "Capturing the eye images");
        }

        return new RgbaImage((int)width, (int)height, pixels);
    }

    /// <summary>
    /// The events still in the queue when the session closed, oldest first: those the application had not taken yet
    /// and the lines the library writes while closing down, as <see cref="VrEventKind.Log"/> events - for a live
    /// session the run's summary and, for each controller, what was sent to release its LED ring and what it
    /// answered. Read by <see cref="Close"/> after the session has ended and before it is freed; empty until then.
    /// Write the Log lines into the application's own log after closing.
    /// </summary>
    public IReadOnlyList<VrEvent> ClosingEvents
    {
        get
        {
            lock (closing)
            {
                return closingEvents;
            }
        }
    }

    /// <summary>
    /// Ends the session cleanly (a live one: display closed, tracking stopped, devices released), keeps what it
    /// queued while closing in <see cref="ClosingEvents"/>, and frees it; idempotent. Waits for calls in progress on
    /// other threads to return first.
    /// </summary>
    public void Close()
    {
        lock (closing)
        {
            if (handle.IsClosed)
            {
                return;
            }

            //End first, without freeing: the close-down's lines arrive as events DURING the end, and a freed session's
            //queue could never be read
            try
            {
                if (NativeMethods.cbhmd_session_end(handle) == (int)VrStatus.Ok)
                {
                    closingEvents = DrainEvents();
                }
            }
            catch (ObjectDisposedException)
            {
                //Another thread freed it meanwhile: nothing left to read
            }

            handle.Dispose();
        }
    }

    /// <inheritdoc cref="Close"/>
    public void Dispose() => Close();

    /// <summary>
    /// Takes every event waiting in the queue (as <see cref="DrainEvents"/> does) and raises the callbacks they carry,
    /// on the calling thread: <see cref="Graphics.AnimationPlayer.ClipFinished"/> for each
    /// <see cref="VrEventKind.ClipFinished"/>, <see cref="SessionLoading.Ready"/> and <see cref="SessionLoading.Ended"/>. No callback ever comes from a native thread; call this once per update
    /// (normally on the game thread, after <see cref="WaitFrame"/>).
    /// </summary>
    /// <returns>The events, oldest first (callbacks already raised).</returns>
    public IReadOnlyList<VrEvent> DispatchEvents()
    {
        FlushDrawings();
        IReadOnlyList<VrEvent> events = DrainEvents();
        SyncDrawingClocks();
        foreach (VrEvent e in events)
        {
            if (e.Kind == VrEventKind.DrawingCue)
            {
                DispatchDrawingEvent(e);
                continue;
            }

            if (e.Kind is VrEventKind.LoadingReady or VrEventKind.LoadingEnded)
            {
                Loading.Dispatch(e);
                continue;
            }

            if (e.Kind != VrEventKind.ClipFinished)
            {
                continue;
            }

            Graphics.AnimationPlayer player;
            lock (players)
            {
                players.TryGetValue(e.Handle, out player);
            }

            Graphics.AnimationState state = player?.StateById((uint)e.Int0);
            if (state != null)
            {
                player.ClipFinished?.Invoke(state);
            }
        }

        return events;
    }

    /// <summary>Remembers the animation player of a model instance (for <see cref="DispatchEvents"/>).</summary>
    internal void RegisterPlayer(ulong instance, Graphics.AnimationPlayer player)
    {
        lock (players)
        {
            players[instance] = player;
        }
    }

    /// <summary>Forgets the animation player of a disposed model instance.</summary>
    internal void ForgetPlayer(ulong instance)
    {
        lock (players)
        {
            players.Remove(instance);
        }
    }

    /// <summary>Keeps a scene object alive (referenced) from its creation until it is disposed or the session closes.</summary>
    internal void Track(Graphics.GraphicsResource resource)
    {
        lock (tracked)
        {
            tracked.Add(resource);
        }
    }

    /// <summary>Stops keeping a disposed scene object.</summary>
    internal void Untrack(Graphics.GraphicsResource resource)
    {
        lock (tracked)
        {
            tracked.Remove(resource);
        }
    }

    /// <summary>The live scene object with this native handle, or null.</summary>
    /// <param name="resource">The handle.</param>
    /// <returns>The object, or null.</returns>
    internal Graphics.GraphicsResource FindTracked(ulong resource)
    {
        if (resource == 0)
        {
            return null;
        }

        lock (tracked)
        {
            foreach (Graphics.GraphicsResource r in tracked)
            {
                if (r.Handle == resource)
                {
                    return r;
                }
            }
        }

        return null;
    }

    /// <summary>Remembers a panel (weakly) so that a ray hit can name it.</summary>
    /// <param name="panel">The panel.</param>
    internal void RegisterPanel(Panel panel)
    {
        lock (panelsByHandle)
        {
            panelsByHandle[panel.Handle] = new WeakReference<Panel>(panel);
        }
    }

    /// <summary>The panel with this native handle, or null.</summary>
    /// <param name="panel">The handle.</param>
    /// <returns>The panel, or null.</returns>
    internal Panel FindPanel(ulong panel)
    {
        lock (panelsByHandle)
        {
            return panelsByHandle.TryGetValue(panel, out WeakReference<Panel> weak) && weak.TryGetTarget(out Panel found) ? found : null;
        }
    }

    /// <summary>The number of live scene objects the session keeps (for tests).</summary>
    internal int TrackedCount
    {
        get
        {
            lock (tracked)
            {
                return tracked.Count;
            }
        }
    }

    internal unsafe uint ResourceStatus(ulong resource)
    {
        uint status = 0;
        NativeCall.Check(NativeMethods.cbhmd_resource_status(handle, resource, &status), "Reading a resource's status");
        return status;
    }

    private unsafe void ReadState(out VrSessionState state, out string reason)
    {
        byte[] buffer = new byte[1024];
        uint s = 0;
        uint len = 0;
        for (int attempt = 0; ; attempt++)
        {
            int status;
            fixed (byte* b = buffer)
            {
                status = NativeMethods.cbhmd_session_state(handle, &s, b, (uint)buffer.Length, &len);
            }

            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                buffer = new byte[len];
                continue;
            }

            NativeCall.Check(status, "Reading the session's state");
            break;
        }

        state = (VrSessionState)s;
        reason = Encoding.UTF8.GetString(buffer, 0, (int)Math.Min(len, (uint)buffer.Length));
    }

    private sealed class BatchScope : IDisposable
    {
        private readonly VrSession session;
        private int done;

        internal BatchScope(VrSession session)
        {
            this.session = session;
        }

        public void Dispose()
        {
            if (Interlocked.Exchange(ref done, 1) == 0)
            {
                batchDepth = Math.Max(0, batchDepth - 1);
                if (batchDepth == 0)
                {
                    session.FlushDrawings();
                }

                NativeCall.Check(NativeMethods.cbhmd_batch_commit(session.handle), "Committing a batch");
            }
        }
    }
}
