using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using System.Text;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Lottie;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Animation.Native.Linked;

/// <summary>
/// The resources descriptions name by handle (pictures, SVG and Lottie documents, brushstroke records, brush tips)
/// uploaded to the native library ONCE each (#105b), before the first description that names
/// them, and released natively (#105c) when the object they were made from is collected. An SVG document is
/// uploaded with its feature switches and the native fonts of its registrations (it is parsed natively with them);
/// it is uploaded again when its handle changes (a reload) or its switches or fonts do. Released at once by
/// <see cref="Release"/> (the contract objects' <c>Dispose</c>, or <c>ReleaseNativeResources</c> on the types that are
/// not disposable); the finalizer releases what the application never released.
/// <para>
/// LIVE pictures are not uploaded here for sessions: each session gets its own (#105d), written in place (#105e) when
/// the application writes the picture (see <see cref="NativeSessionDrawings"/>). A render outside a session (an
/// export, a mask, a map) takes a snapshot of the live picture's pixels as they are (#105b, kind 6).
/// </para>
/// </summary>
internal static class NativeDrawingResources
{
    // What was uploaded for an object; collected with it, then the native copy is released (finalizer)
    private sealed class Uploaded
    {
        public uint Kind;
        public long Id;
        public string Signature;

        ~Uploaded()
        {
            try { NativeMethods.cbhmd_drawing_resource_release(Kind, (ulong)Id); }
            catch (Exception) { /* The library is going away with the process: nothing to release. */ }
        }
    }

    private static readonly ConditionalWeakTable<object, Uploaded> s_uploaded = new ConditionalWeakTable<object, Uploaded>();

    /// <summary>Uploads every resource of a description that is not uploaded as it is now.</summary>
    /// <param name="slots">The description's resources.</param>
    /// <param name="liveSnapshots">True to upload live pictures as snapshots of their pixels (renders outside a session).</param>
    public static void Upload(IReadOnlyList<CbdsResourceSlot> slots, bool liveSnapshots)
    {
        foreach (CbdsResourceSlot slot in slots)
        {
            if (slot.Kind == CbdsFormat.ResourceLive && !liveSnapshots) { continue; }
            Upload(slot);
        }
    }

    private static unsafe void Upload(CbdsResourceSlot slot)
    {
        uint features = 0;
        ulong[] fonts = Array.Empty<ulong>();
        string family = null;
        var lottieOptions = new DrawingLottieOptions();
        if (slot.Key is DrawingSvg svg)
        {
            features = (uint)svg.Features;
            fonts = NativeDrawingFonts.Of(svg.Fonts.Registry);
            FontRegistry_First(svg, out family);
        }
        else if (slot.Key is DrawingLottie lottie)
        {
            lottieOptions = lottie.Options ?? lottieOptions;
        }
        string signature = slot.Kind + ":" + slot.Id + ":" + features + ":" + String.Join(",", fonts) + ":" + lottieOptions.MaxRepeaterCopies + ":" + lottieOptions.DrawSolidLayers;
        Uploaded existing;
        lock (s_uploaded)
        {
            if (s_uploaded.TryGetValue(slot.Key, out existing) && existing.Signature == signature && slot.Kind != CbdsFormat.ResourceLive) { return; }
        }
        NativeLibraryLoader.EnsureLoaded();
        byte[] contents = slot.Contents();
        var r = new NDrawingResource
        {
            Size = (uint)sizeof(NDrawingResource),
            Kind = slot.Kind,
            Id = (ulong)slot.Id,
            Flags = slot.Flags,
            Width = (uint)slot.Width,
            Height = (uint)slot.Height,
            SvgFeatures = features,
            LottieMaxRepeaterCopies = (uint)lottieOptions.MaxRepeaterCopies,
            LottieDrawSolidLayers = lottieOptions.DrawSolidLayers ? (byte)1 : (byte)0,
        };
        byte[] familyBytes = family == null ? Array.Empty<byte>() : Encoding.UTF8.GetBytes(family);
        fixed (byte* data = contents)
        fixed (ulong* f = fonts)
        fixed (byte* fam = familyBytes)
        {
            NativeCall.Check(NativeMethods.cbhmd_drawing_resource_set(&r, data, (ulong)contents.Length, f, (uint)fonts.Length, fam, (uint)familyBytes.Length),
                "Sending a drawing's resource (" + slot.Key.GetType().Name + ") to the native library");
        }
        lock (s_uploaded)
        {
            if (existing != null && (existing.Kind != slot.Kind || existing.Id != slot.Id))
            {
                // The object crosses under a new handle now (a reloaded document): the old copy goes.
                NativeMethods.cbhmd_drawing_resource_release(existing.Kind, (ulong)existing.Id);
                GC.SuppressFinalize(existing);
            }
            if (existing != null) { GC.SuppressFinalize(existing); }
            s_uploaded.AddOrUpdate(slot.Key, new Uploaded { Kind = slot.Kind, Id = slot.Id, Signature = signature });
        }
    }

    /// <summary>
    /// Releases the native copy uploaded for an object at once (its Dispose, or the explicit release of the contract's
    /// types that are not disposable); nothing when none was uploaded. The finalizer is the safety net otherwise.
    /// </summary>
    /// <param name="owner">The object the copy was made from.</param>
    public static void Release(object owner)
    {
        Uploaded existing;
        lock (s_uploaded)
        {
            if (!s_uploaded.TryGetValue(owner, out existing)) { return; }
            s_uploaded.Remove(owner);
        }
        GC.SuppressFinalize(existing);
        try { NativeMethods.cbhmd_drawing_resource_release(existing.Kind, (ulong)existing.Id); }
        catch (Exception) { /* The library is going away with the process: nothing to release. */ }
    }

    // The family an SVG document's text falls back to: its first registration's name (the writer's SVGD rule)
    private static void FontRegistry_First(DrawingSvg svg, out string family)
    {
        family = null;
        foreach (Text.FontRegistry.Registration r in svg.Fonts.Registry.GetRegistrations())
        {
            family = r.Name;
            break;
        }
    }
}
