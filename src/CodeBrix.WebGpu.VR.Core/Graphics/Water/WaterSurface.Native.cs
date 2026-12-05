using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the water surface: its handle once added to a scene, the commit and the removal.</summary>
/// <remarks>
/// COST - water is the scene's most expensive feature. While a surface is in the scene every eye is drawn in TWO passes
/// with a capture of the eye's picture between them, and the frame never uses multiview. On the development GPU (a
/// large pond, both eyes at full resolution) the default look costs about +20.6 ms - screen-space reflections about
/// 13 ms and caustics about 2 ms of it - which is far too dear for 90 Hz there; without both about +5.4 ms (+3.4 ms at
/// render scale 0.75). Turn <see cref="WaterLook.ScreenReflections"/> off (and possibly <see cref="WaterLook.Caustics"/>)
/// on this class of GPU.
/// </remarks>
public sealed partial class WaterSurface : IDisposable
{
    private VrSession session;
    private ulong handle;

    /// <summary>The native handle once added to a scene (0 before, and after <see cref="Dispose"/>).</summary>
    public ulong Handle => handle;

    /// <summary>True once added to a scene and not disposed.</summary>
    public bool IsInScene => handle != 0;

    /// <summary>Removes the surface from the scene (a command). Safe to call twice; it may be added again afterwards.</summary>
    public void Dispose()
    {
        ulong h = handle;
        handle = 0;
        if (h == 0 || session == null || session.IsClosed)
        {
            return;
        }

        try
        {
            NativeCall.Check(NativeMethods.cbhmd_destroy(session.Native, h), "Removing a water surface");
        }
        catch (ObjectDisposedException)
        {
        }
        catch (VrException ex) when (ex.Status is VrStatus.WrongState or VrStatus.InvalidHandle)
        {
        }
    }

    /// <summary>Makes the native surface (<see cref="Scene.Add(WaterSurface)"/>).</summary>
    /// <param name="owner">The session.</param>
    internal unsafe void AddTo(VrSession owner)
    {
        if (handle != 0)
        {
            throw new InvalidOperationException("The water surface is already in a scene; dispose it to take it out first.");
        }

        NWaterSurface n = ToNative(out NGerstner[] waves);
        fixed (NGerstner* w = waves)
        {
            NativeCall.Check(NativeMethods.cbhmd_water_surface_create(owner.Native, &n, waves.Length > 0 ? w : null, (uint)waves.Length, out ulong made), "Adding a water surface");
            handle = made;
        }

        session = owner;
    }

    partial void OnCommit()
    {
        if (handle == 0 || session == null)
        {
            return;
        }

        Update();
    }

    private unsafe void Update()
    {
        NWaterSurface n = ToNative(out NGerstner[] waves);
        fixed (NGerstner* w = waves)
        {
            NativeCall.Check(NativeMethods.cbhmd_water_surface_update(session.Native, handle, &n, waves.Length > 0 ? w : null, (uint)waves.Length), "Updating a water surface");
        }
    }

    private unsafe NWaterSurface ToNative(out NGerstner[] waves)
    {
        WaterLook look = Look ?? new WaterLook();
        WaterDetail detail = Detail;
        WaterCaustics caustics = look.Caustics;
        WaterSheen sheen = look.Sheen ?? new WaterSheen();
        WaterField field = Field;
        ulong fieldHandle = 0;
        if (field != null)
        {
            GraphicsResource source = (GraphicsResource)field.WaveField ?? field.Texture;
            source.ThrowIfDisposed();
            fieldHandle = source.Handle;
        }

        Mask?.ThrowIfDisposed();
        List<NGerstner> list = new List<NGerstner>();
        if (OpenWaves != null)
        {
            foreach (GerstnerWave wave in OpenWaves.Waves)
            {
                list.Add(new NGerstner { Direction = wave.Direction, Wavelength = wave.Wavelength, Amplitude = wave.Amplitude, Steepness = wave.Steepness, Phase = wave.Phase, Speed = wave.Speed ?? float.NaN });
            }
        }

        waves = list.ToArray();
        Vector2 flow = float.IsFinite(Flow.X) && float.IsFinite(Flow.Y) ? Flow : Vector2.Zero;
        return new NWaterSurface
        {
            Size = (uint)sizeof(NWaterSurface),
            Center = Interop.Native.FromVector3(Center),
            Extent = new NVec2 { X = Size.X, Y = Size.Y },
            Rotation = Rotation,
            Grid = (uint)Math.Clamp(Grid, 1, MaxGrid),
            Field = fieldHandle,
            FieldExtent = field == null ? default : new NVec2 { X = field.Size.X, Y = field.Size.Y },
            HeightScale = field?.HeightScale ?? 1f,
            Displace = Interop.Native.Flag(field?.Displace ?? false),
            HasWaves = Interop.Native.Flag(waves.Length > 0),
            ScreenReflections = Interop.Native.Flag(look.ScreenReflections),
            LocalLightHighlights = Interop.Native.Flag(look.LocalLightHighlights),
            Gravity = OpenWaves?.Gravity ?? 0f,
            DetailStrength = detail?.Strength ?? 0f,
            DetailWavelength = detail?.Wavelength ?? 0.35f,
            DetailSpeed = detail?.Speed ?? 0f,
            DetailSeed = detail?.Seed ?? 1u,
            Absorption = Interop.Native.FromVector3(look.Absorption),
            ScatteringColor = Interop.Native.FromVector3(look.ScatteringColor),
            Turbidity = look.Turbidity,
            Refraction = look.Refraction,
            Reflectivity = look.Reflectivity,
            Roughness = look.Roughness,
            SunGlint = look.SunGlint,
            HasCaustics = Interop.Native.Flag(caustics != null),
            ReceivesShadows = Interop.Native.Flag(look.ReceivesShadows),
            CausticsStrength = caustics?.Strength ?? 0f,
            CausticsScale = caustics?.Scale ?? 1f,
            CausticsSpeed = caustics?.Speed ?? 0f,
            CausticsFocus = caustics?.Focus ?? 0.5f,
            CausticsDepthFade = caustics?.DepthFade ?? 1f,
            SoftShore = look.SoftShore,
            SheenStrength = sheen.Strength,
            SheenScale = sheen.Scale,
            SheenDrift = sheen.Drift,
            SheenSlopeGain = sheen.SlopeGain,
            SheenHeightGain = sheen.HeightGain,
            Mask = Mask?.Handle ?? 0,
            MaskThreshold = Mask?.ShaderThreshold ?? 0f,
            Flow = new NVec2 { X = flow.X, Y = flow.Y },
        };
    }
}
