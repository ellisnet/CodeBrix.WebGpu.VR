using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Animation.Native.Linked;

/// <summary>
/// The drawings of one VR session: per 2D <see cref="DrawingSession"/> shown on its panels, ONE native drawing (#105)
/// that every panel showing the session shares, its commits, its clock and its events.
/// </summary>
internal sealed class NativeSessionDrawings
{
    private static readonly ConditionalWeakTable<VrSession, NativeSessionDrawings> s_sessions = new ConditionalWeakTable<VrSession, NativeSessionDrawings>();

    // Live pictures sent to some session, by their id (writes are forwarded to every session that has them)
    private static readonly List<WeakReference<NativeSessionDrawings>> s_withLives = new List<WeakReference<NativeSessionDrawings>>();

    private readonly VrSession _vr;
    private readonly object _locker = new object();
    private readonly Dictionary<DrawingSession, Link> _links = new Dictionary<DrawingSession, Link>(ReferenceEqualityComparer.Instance);
    private readonly Dictionary<long, WeakReference<LivePicture>> _lives = new Dictionary<long, WeakReference<LivePicture>>();

    private NativeSessionDrawings(VrSession vr)
    {
        _vr = vr;
    }

    /// <summary>Hooks the live pictures' writes (called once when the assembly loads).</summary>
    internal static void Install() => LivePicture.Written += OnLiveWritten;

    /// <summary>The drawings of a VR session (made at the first use).</summary>
    internal static NativeSessionDrawings Of(VrSession vr) => s_sessions.GetValue(vr, v => new NativeSessionDrawings(v));

    /// <summary>The drawings of a VR session if it has any.</summary>
    internal static NativeSessionDrawings Find(VrSession vr) => s_sessions.TryGetValue(vr, out NativeSessionDrawings d) ? d : null;

    /// <summary>The native drawing of a 2D session in this VR session (made and committed at the first use).</summary>
    internal Link LinkOf(DrawingSession session)
    {
        lock (_locker)
        {
            if (_links.TryGetValue(session, out Link existing)) { return existing; }
            var link = new Link(this, session);
            _links[session] = link;
            session.AddCommitTarget(link);
            session.DrawingChanged += link.OnDrawingChanged;
            session.RedrawRequested += link.OnRedrawRequested;
            return link;
        }
    }

    /// <summary>Forgets the native drawing of a 2D session no panel shows any more (destroyed natively).</summary>
    internal void Release(Link link)
    {
        lock (_locker)
        {
            if (!_links.Remove(link.Session)) { return; }
        }
        link.Session.RemoveCommitTarget(link);
        link.Session.DrawingChanged -= link.OnDrawingChanged;
        link.Session.RedrawRequested -= link.OnRedrawRequested;
        link.Unhook();
        if (!_vr.IsClosed)
        {
            try { NativeCall.Check(NativeMethods.cbhmd_destroy(_vr.Native, link.Handle), "Destroying a drawing"); }
            catch (ObjectDisposedException) { /* The session closed meanwhile: the drawing went with it. */ }
            catch (VrException ex) when (ex.Status == VrStatus.WrongState) { /* Closing: it goes with the session. */ }
        }
    }

    private Link[] Links()
    {
        lock (_locker) { return new List<Link>(_links.Values).ToArray(); }
    }

    /// <summary>
    /// Sends every waiting change (descriptions changed since their last commit, clocks) - all of them in ONE batch, so
    /// that every drawing's description and the commands that follow it are applied in the same frame - and lets go of
    /// the copies of live pictures collected without being disposed.
    /// </summary>
    internal void Flush()
    {
        // (The batch below ends with a flush of its own: it finds this one running and leaves the work to it.)
        if (_vr.IsClosed || t_flushing) { return; }
        t_flushing = true;
        try
        {
            DropCollectedLives();
            Link[] links = Links();
            if (links.Length == 0) { return; }
            using (_vr.Batch())
            {
                foreach (Link link in links) { link.Flush(); }
            }
        }
        finally
        {
            t_flushing = false;
        }
    }

    // A flush is running on this thread
    [ThreadStatic]
    private static bool t_flushing;

    /// <summary>Brings the playback controllers driving drawings to their native clocks.</summary>
    internal void SyncClocks()
    {
        foreach (Link link in Links()) { link.SyncClock(); }
    }

    /// <summary>Raises a drawing event on the panels that show the drawing.</summary>
    internal void Dispatch(VrEvent e)
    {
        foreach (Link link in Links())
        {
            if (link.Handle == e.Handle) { link.Dispatch(e); }
        }
    }

    // ---- live pictures

    /// <summary>Sends the LIVE pictures among a description's resources to this session (each once; their writes follow).</summary>
    internal void SendLivePictures(IReadOnlyList<CbdsResourceSlot> slots)
    {
        foreach (CbdsResourceSlot slot in slots)
        {
            if (slot.Kind == CbdsFormat.ResourceLive) { EnsureLive(slot); }
        }
    }

    // Sends a live picture to this session once (its later writes follow it)
    private unsafe void EnsureLive(CbdsResourceSlot slot)
    {
        var live = (LivePicture)slot.Key;
        lock (_locker)
        {
            if (_lives.TryGetValue(live.Id, out WeakReference<LivePicture> known) && known.TryGetTarget(out _)) { return; }
            _lives[live.Id] = new WeakReference<LivePicture>(live);
        }
        lock (s_withLives)
        {
            if (!s_withLives.Exists(w => w.TryGetTarget(out NativeSessionDrawings d) && ReferenceEquals(d, this))) { s_withLives.Add(new WeakReference<NativeSessionDrawings>(this)); }
        }
        byte[] pixels = live.ToRgba();
        fixed (byte* p = pixels)
        {
            NativeCall.Check(NativeMethods.cbhmd_drawing_live_set(_vr.Native, (ulong)live.Id, (uint)live.Width, (uint)live.Height, p, (ulong)pixels.Length), "Sending a live picture");
        }
    }

    /// <summary>A live picture was disposed: every session that has a copy lets it go now (#105f).</summary>
    internal static void ReleaseLive(LivePicture live)
    {
        foreach (NativeSessionDrawings d in WithLives()) { d.DropLive(live.Id); }
    }

    private static NativeSessionDrawings[] WithLives()
    {
        lock (s_withLives)
        {
            s_withLives.RemoveAll(w => !w.TryGetTarget(out _));
            var list = new List<NativeSessionDrawings>();
            foreach (WeakReference<NativeSessionDrawings> w in s_withLives)
            {
                if (w.TryGetTarget(out NativeSessionDrawings d)) { list.Add(d); }
            }
            return list.ToArray();
        }
    }

    // Lets this session's copy of a live picture go (a disposed picture, or one collected without Dispose)
    private void DropLive(long id)
    {
        lock (_locker)
        {
            if (!_lives.Remove(id)) { return; }
        }
        if (_vr.IsClosed) { return; }
        try { NativeCall.Check(NativeMethods.cbhmd_drawing_live_release(_vr.Native, (ulong)id), "Releasing a live picture"); }
        catch (ObjectDisposedException) { /* The session closed meanwhile: the copy went with it. */ }
    }

    // The live pictures this session has that were collected without Dispose: their copies go (the safety net)
    private void DropCollectedLives()
    {
        var dead = new List<long>();
        lock (_locker)
        {
            foreach (KeyValuePair<long, WeakReference<LivePicture>> e in _lives)
            {
                if (!e.Value.TryGetTarget(out _)) { dead.Add(e.Key); }
            }
        }
        foreach (long id in dead) { DropLive(id); }
    }

    private static void OnLiveWritten(LivePicture live, Rectangle area)
    {
        NativeSessionDrawings[] sessions = WithLives();
        if (sessions.Length == 0) { return; }
        byte[] all = live.ToRgba();
        var region = new byte[area.Width * area.Height * 4];
        for (int row = 0; row < area.Height; row++)
        {
            Buffer.BlockCopy(all, ((area.Y + row) * live.Width + area.X) * 4, region, row * area.Width * 4, area.Width * 4);
        }
        foreach (NativeSessionDrawings d in sessions) { d.WriteLive(live, area, region); }
    }

    private unsafe void WriteLive(LivePicture live, Rectangle area, byte[] region)
    {
        lock (_locker)
        {
            if (!_lives.ContainsKey(live.Id)) { return; }
        }
        if (_vr.IsClosed) { return; }
        var rect = new NPixelRect { X = (uint)area.X, Y = (uint)area.Y, Width = (uint)area.Width, Height = (uint)area.Height };
        fixed (byte* p = region)
        {
            NativeCall.Check(NativeMethods.cbhmd_drawing_live_write(_vr.Native, (ulong)live.Id, &rect, p, (ulong)region.Length), "Writing a live picture");
        }
    }

    /// <summary>
    /// One 2D session's native drawing in this VR session: the commit target its <see cref="DrawingSession.Commit"/>
    /// sends to, the panels showing it, its clock (a fixed time, or the session's <see cref="DrawingSession.Playback"/>
    /// controller, followed natively).
    /// </summary>
    internal sealed class Link : IDrawingCommitTarget
    {
        private readonly NativeSessionDrawings _owner;
        private readonly HashSet<Panel> _panels = new HashSet<Panel>();
        private bool _descriptionWaits;
        private bool _clockWaits;
        private PlaybackController _controller;
        private bool _controllerSent;

        internal Link(NativeSessionDrawings owner, DrawingSession session)
        {
            _owner = owner;
            Session = session;
            ulong handle = 0;
            unsafe
            {
                NativeCall.Check(NativeMethods.cbhmd_drawing_create(owner._vr.Native, &handle), "Creating a drawing");
            }
            Handle = handle;
            _descriptionWaits = true;
        }

        /// <summary>The 2D session.</summary>
        public DrawingSession Session { get; }

        /// <summary>The native drawing's handle.</summary>
        public ulong Handle { get; }

        /// <summary>The panels showing it.</summary>
        public Panel[] Panels
        {
            get { lock (_panels) { return new List<Panel>(_panels).ToArray(); } }
        }

        /// <summary>A panel shows the drawing.</summary>
        public void AddPanel(Panel panel)
        {
            lock (_panels) { _panels.Add(panel); }
        }

        /// <summary>A panel no longer shows it; the last one lets the native drawing go.</summary>
        public void RemovePanel(Panel panel)
        {
            bool last;
            lock (_panels)
            {
                _panels.Remove(panel);
                last = _panels.Count == 0;
            }
            if (last) { _owner.Release(this); }
        }

        internal void OnDrawingChanged(object sender, EventArgs e) => _descriptionWaits = true;

        internal void OnRedrawRequested(object sender, EventArgs e) => _clockWaits = true;

        /// <inheritdoc />
        public void Commit(DrawingSession session, DrawingDescription description)
        {
            // A VR session that has closed takes nothing more (its drawings went with it)
            if (_owner._vr.IsClosed) { return; }
            Send(description);
        }

        // Sends a description: its resources first (once each), its live pictures to this session, then the blob
        //  with the native fonts its FONT records name, then the clock
        private unsafe void Send(DrawingDescription description)
        {
            NativeDrawingResources.Upload(description.Slots, liveSnapshots: false);
            ulong[] fonts = NativeDrawingFonts.Of(description.Fonts);
            byte[] blob = description.Blob;
            // One batch: the live pictures it names, the description and its clock are applied in the same frame
            using (_owner._vr.Batch())
            {
                _owner.SendLivePictures(description.Slots);
                fixed (byte* b = blob)
                fixed (ulong* f = fonts)
                {
                    NativeCall.Check(NativeMethods.cbhmd_drawing_scene_set(_owner._vr.Native, Handle, b, (ulong)blob.Length, f, (uint)fonts.Length), "Committing a drawing");
                }
                _descriptionWaits = false;
                SendClock(force: false);
            }
        }

        /// <summary>Sends what waits: the description (when the drawing changed since its last commit), the clock.</summary>
        public void Flush()
        {
            if (_owner._vr.IsClosed) { return; }
            if (_descriptionWaits)
            {
                Send(DrawingDescription.Capture(Session));
                return;
            }
            SendClock(force: false);
        }

        // The clock: the playback controller's (sent whole when it is new; its commands follow as they happen), or the
        //  session's fixed time
        private unsafe void SendClock(bool force)
        {
            PlaybackController controller = Session.Playback;
            if (!ReferenceEquals(controller, _controller))
            {
                Unhook();
                _controller = controller;
                _controllerSent = false;
                if (controller != null) { controller.Changed += OnControllerChanged; }
            }
            if (controller != null)
            {
                if (_controllerSent && !force) { return; }
                SendController(controller, 2 | 4 | 8 | 16 | 32 | 64);
                _controllerSent = true;
                return;
            }
            if (!_clockWaits && !force) { return; }
            var c = new NDrawingClock { Size = (uint)sizeof(NDrawingClock), Mask = 1, Time = Session.Time };
            NativeCall.Check(NativeMethods.cbhmd_drawing_clock_set(_owner._vr.Native, Handle, &c), "Setting a drawing's time");
            _clockWaits = false;
        }

        private unsafe void SendController(PlaybackController p, uint mask)
        {
            var c = new NDrawingClock
            {
                Size = (uint)sizeof(NDrawingClock),
                Mask = mask | 2,
                Time = p.Time,
                Speed = p.Speed,
                MaxStep = p.MaxStep,
                Duration = p.Duration,
                FramesPerSecond = p.Timeline.FramesPerSecond,
                Playing = p.IsPlaying ? (byte)1 : (byte)0,
                Looping = p.IsLooping ? (byte)1 : (byte)0,
            };
            NativeCall.Check(NativeMethods.cbhmd_drawing_clock_set(_owner._vr.Native, Handle, &c), "Setting a drawing's playback");
        }

        // A command of the controller (play, pause, seek, speed, loop, step): forwarded to the native clock at once
        private void OnControllerChanged(PlaybackController controller, int what)
        {
            if (!ReferenceEquals(controller, _controller) || !_controllerSent || _owner._vr.IsClosed) { return; }
            SendController(controller, (uint)what);
        }

        internal void Unhook()
        {
            if (_controller != null) { _controller.Changed -= OnControllerChanged; }
            _controller = null;
        }

        /// <summary>Brings the controller (if one drives the drawing) to the native clock.</summary>
        public unsafe void SyncClock()
        {
            PlaybackController controller = _controller;
            if (controller == null || !_controllerSent || _owner._vr.IsClosed) { return; }
            var state = new NDrawingClockState { Size = (uint)sizeof(NDrawingClockState) };
            if (NativeMethods.cbhmd_drawing_clock_read(_owner._vr.Native, Handle, &state) != (int)VrStatus.Ok) { return; }
            if ((state.Flags & 8) != 0 && (state.Flags & 1) != 0) { controller.Synchronize(state.Time, (state.Flags & 2) != 0); }
        }

        /// <summary>The drawing's clock as the last frame left it (null before the first frame).</summary>
        public unsafe DrawingClockState ReadClock()
        {
            var state = new NDrawingClockState { Size = (uint)sizeof(NDrawingClockState) };
            NativeCall.Check(NativeMethods.cbhmd_drawing_clock_read(_owner._vr.Native, Handle, &state), "Reading a drawing's clock");
            return (state.Flags & 8) == 0 ? null : new DrawingClockState(state.Time, (state.Flags & 1) != 0, (state.Flags & 2) != 0, (state.Flags & 4) != 0, state.Frame, state.Redraws);
        }

        /// <summary>Raises a drawing event on the panels that show the drawing.</summary>
        public void Dispatch(VrEvent e)
        {
            DrawingCueKind kind = e.Int0 switch
            {
                0 => DrawingCueKind.Entered,
                1 => DrawingCueKind.Left,
                _ => DrawingCueKind.PlaybackEnded,
            };
            var args = new DrawingCueEventArgs(Session, kind, e.Text, e.Time);
            foreach (Panel panel in Panels) { panel.RaiseDrawingCue(args); }
        }
    }
}
