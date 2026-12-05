using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using System.Text;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Animation.Native.Linked;

/// <summary>
/// The native DRAWING FONTS (#105a) of the 2D contract's font registrations: one native font per registration (its
/// file's bytes, the name text asks for it by, its axis values), made the first time a drawing or a text service
/// needs it and kept as long as the registration's bytes live, or until FontRegistry.ReleaseNativeFonts releases them
/// at once. Drawings and services name the fonts they may use as a list of these handles, in the registry's order
/// (the first is the default family). When the bytes are collected, their native fonts are destroyed (#13 with no
/// session) - the safety net; drawings already made with them keep them.
/// </summary>
internal static class NativeDrawingFonts
{
    // Per font file (the bytes array a registration keeps): the native fonts made from it, by name and axis values
    private static readonly ConditionalWeakTable<byte[], Made> s_fonts = new ConditionalWeakTable<byte[], Made>();

    // The native fonts made from one font file; destroyed when the file's bytes (and so this) are collected
    private sealed class Made
    {
        public readonly Dictionary<string, ulong> Handles = new Dictionary<string, ulong>();

        ~Made()
        {
            lock (Handles)
            {
                foreach (ulong h in Handles.Values) { NativeMethods.cbhmd_destroy_font(0, h); }
            }
        }
    }

    /// <summary>
    /// Destroys at once the native fonts made from a registry's registrations (FontRegistry.ReleaseNativeFonts); they are
    /// made again when a drawing or a service needs them. Drawings already made keep theirs.
    /// </summary>
    /// <param name="registry">The registry.</param>
    public static void Release(FontRegistry registry)
    {
        if (registry == null) { return; }
        foreach (FontRegistry.Registration r in registry.GetRegistrations())
        {
            if (!s_fonts.TryGetValue(r.Data, out Made made)) { continue; }
            ulong[] handles;
            lock (made.Handles)
            {
                handles = new List<ulong>(made.Handles.Values).ToArray();
                made.Handles.Clear();
            }
            foreach (ulong h in handles) { NativeMethods.cbhmd_destroy_font(0, h); }
        }
    }

    /// <summary>The native fonts of a registry's registrations, in its order.</summary>
    /// <param name="registry">The registry (null: none).</param>
    /// <returns>The handles.</returns>
    public static ulong[] Of(FontRegistry registry)
    {
        if (registry == null) { return Array.Empty<ulong>(); }
        FontRegistry.Registration[] all = registry.GetRegistrations();
        var handles = new ulong[all.Length];
        for (int i = 0; i < all.Length; i++) { handles[i] = Of(all[i]); }
        return handles;
    }

    /// <summary>The native fonts of a description's FONT records (the registrations its writer named), in their order.</summary>
    /// <param name="registrations">The registrations.</param>
    /// <returns>The handles.</returns>
    public static ulong[] Of(IReadOnlyList<FontRegistry.Registration> registrations)
    {
        var handles = new ulong[registrations.Count];
        for (int i = 0; i < handles.Length; i++) { handles[i] = Of(registrations[i]); }
        return handles;
    }

    /// <summary>The native font of one registration (made at the first call).</summary>
    /// <param name="registration">The registration.</param>
    /// <returns>Its handle.</returns>
    public static unsafe ulong Of(FontRegistry.Registration registration)
    {
        var sb = new StringBuilder(registration.Name);
        var variations = registration.Variations ?? Array.Empty<CodeBrix.Imaging.Fonts.FontVariation>();
        var native = new NFontVariation[variations.Length];
        for (int i = 0; i < variations.Length; i++)
        {
            string tag = variations[i].Tag.ToString();
            native[i] = new NFontVariation { Tag = tag.Length == 4 ? CbdsFormat.TagValue(tag) : 0u, Value = variations[i].Value };
            sb.Append('|').Append(tag).Append('=').Append(variations[i].Value.ToString("R", System.Globalization.CultureInfo.InvariantCulture));
        }
        string key = sb.ToString();
        Dictionary<string, ulong> made = s_fonts.GetValue(registration.Data, _ => new Made()).Handles;
        lock (made)
        {
            if (made.TryGetValue(key, out ulong existing)) { return existing; }
            NativeLibraryLoader.EnsureLoaded();
            byte[] name = Encoding.UTF8.GetBytes(registration.Name);
            ulong handle = 0;
            fixed (byte* data = registration.Data)
            fixed (byte* n = name)
            fixed (NFontVariation* v = native)
            {
                NativeCall.Check(NativeMethods.cbhmd_drawing_font_create(data, (uint)registration.Data.Length, n, (uint)name.Length, v, (uint)native.Length, &handle),
                    "Registering the font '" + registration.Name + "' with the native 2D engine");
            }
            made[key] = handle;
            return handle;
        }
    }
}
