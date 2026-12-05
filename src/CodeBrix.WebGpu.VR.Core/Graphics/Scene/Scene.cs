using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The retained 3D scene of a session (<c>session.Scene</c>; VR addition): its lighting, sky, fog, ground, fade, tone
/// mapping, bloom, render quality and comfort vignette, its mesh instances, levels of detail, glow layers, particle
/// systems and water surfaces, and ray casts against what the last frame drew. The native side draws it for both eyes
/// every frame; nothing here is per frame.
/// </summary>
/// <remarks>
/// Every setter is a command (applied between two frames, together with the rest of its <see cref="VrSession.Batch"/>);
/// a getter returns what the application set, or null before it set anything (the session's default look: the runtime's
/// grey-blue sky, a light fog and an endless grey ground; the default lighting).
/// </remarks>
public sealed class Scene
{
    private readonly VrSession session;
    private SceneLighting lighting;
    private SkySettings sky;
    private Fog fog;
    private Ground ground;
    private FadeSettings fade;
    private ToneMapping toneMapping;
    private RenderQuality quality;
    private float vignette;
    private BloomSettings bloom;
    private EnvironmentMap waterReflectionEnvironment;
    private bool rayTablePublished;

    internal Scene(VrSession session)
    {
        this.session = session;
    }

    /// <summary>
    /// The lighting. Assigning sends the whole state (one command); mutating the object afterwards sends nothing until
    /// it is assigned again or <see cref="ApplyLighting"/> is called.
    /// </summary>
    public SceneLighting Lighting
    {
        get => lighting;
        set
        {
            ArgumentNullException.ThrowIfNull(value);
            lighting = value;
            ApplyLighting();
        }
    }

    /// <summary>
    /// Sends <see cref="Lighting"/> as it is now (after changing the object or its lights): the lighting, the local
    /// lights and the shadows, in one batch.
    /// </summary>
    public unsafe void ApplyLighting()
    {
        SceneLighting l = lighting ?? new SceneLighting();
        using IDisposable batch = session.Batch();
        NLighting n = new NLighting
        {
            Size = (uint)sizeof(NLighting),
            LightDirection = Interop.Native.FromVector3(l.LightDirection),
            LightColor = new NVec4 { X = l.LightColor.R, Y = l.LightColor.G, Z = l.LightColor.B, W = l.LightColor.A },
            LightIntensity = l.LightIntensity,
            AmbientColor = new NVec3 { X = l.AmbientColor.R, Y = l.AmbientColor.G, Z = l.AmbientColor.B },
            Exposure = l.Exposure,
            HasGroundColor = Interop.Native.Flag(l.AmbientGroundColor.HasValue),
            AdditionalCount = (uint)Math.Min(l.AdditionalLights.Count, SceneLighting.MaxDirectionalLights - 1),
        };
        if (l.AmbientGroundColor.HasValue)
        {
            Color4 g = l.AmbientGroundColor.Value;
            n.AmbientGroundColor = new NVec3 { X = g.R, Y = g.G, Z = g.B };
        }

        NDirectionalLight* extra = (NDirectionalLight*)n.Additional;
        for (int i = 0; i < n.AdditionalCount; i++)
        {
            DirectionalLight d = l.AdditionalLights[i];
            extra[i] = new NDirectionalLight { Direction = Interop.Native.FromVector3(d.Direction), Color = new NVec3 { X = d.Color.R, Y = d.Color.G, Z = d.Color.B }, Intensity = d.Intensity };
        }

        if (l.Ambient == AmbientLighting.Environment)
        {
            EnvironmentMap environment = l.Environment ?? session.Graphics.DefaultEnvironment;
            environment.ThrowIfDisposed();
            n.AmbientMode = 0;
            n.Environment = environment.Handle;
        }
        else
        {
            n.AmbientMode = 1;
        }

        n.EnvironmentIntensity = l.EnvironmentIntensity;
        n.EnvironmentRotation = l.EnvironmentRotation;
        n.AmbientUp = Interop.Native.FromVector3(l.AmbientUp);
        NativeCall.Check(NativeMethods.cbhmd_lighting_set(session.Native, &n), "Setting the lighting");
        SendLocalLights(l, out bool spotCasts);
        SendShadows(l, spotCasts);
    }

    private unsafe void SendLocalLights(SceneLighting l, out bool spotCasts)
    {
        spotCasts = false;
        NLocalLight[] lights = new NLocalLight[l.LocalLights.Count];
        int count = 0;
        foreach (LocalLight light in l.LocalLights)
        {
            if (light == null)
            {
                continue;
            }

            NLocalLight n = new NLocalLight
            {
                Position = Interop.Native.FromVector3(light.Position),
                Color = new NVec3 { X = light.Color.R, Y = light.Color.G, Z = light.Color.B },
                Intensity = light.Intensity,
                Range = light.Range,
            };
            if (light is SpotLight spot)
            {
                n.Kind = 1;
                n.Direction = Interop.Native.FromVector3(spot.Direction);
                n.InnerAngle = spot.InnerAngle;
                n.OuterAngle = spot.OuterAngle;
                n.CastsShadows = Interop.Native.Flag(spot.CastsShadows);
                spotCasts |= spot.CastsShadows;
            }

            lights[count++] = n;
        }

        fixed (NLocalLight* p = lights)
        {
            NativeCall.Check(NativeMethods.cbhmd_local_lights_set(session.Native, count > 0 ? p : null, (uint)count), "Setting the local lights");
        }
    }

    private unsafe void SendShadows(SceneLighting l, bool spotCasts)
    {
        SunShadowSettings sun = l.SunShadows ?? new SunShadowSettings();
        NSunShadows n = new NSunShadows
        {
            Size = (uint)sizeof(NSunShadows),
            Enabled = Interop.Native.Flag(sun.Enabled),
            MapSize = (uint)sun.MapSize,
            Cascades = (uint)sun.CascadeCount,
            RegionMin = Interop.Native.FromVector3(sun.RegionMin),
            RegionMax = Interop.Native.FromVector3(sun.RegionMax),
            Softness = (uint)Math.Clamp(sun.Softness, 1, 25),
            Strength = sun.Strength,
            CascadeReach = sun.CascadeReach,
            SplitWeight = sun.CascadeSplitWeight,
            CascadeBlend = sun.CascadeBlend,
        };
        SpotShadowSettings spot = l.SpotShadows;
        NSpotShadows s = spot == null ? default : new NSpotShadows { Size = (uint)sizeof(NSpotShadows), MapSize = (uint)spot.MapSize, Softness = (uint)Math.Clamp(spot.Softness, 1, 25), Strength = spot.Strength };
        NativeCall.Check(NativeMethods.cbhmd_shadows_set(session.Native, &n, spot != null && spotCasts ? &s : null), "Setting the shadows");
    }

    /// <summary>The sky (sent on assignment).</summary>
    public unsafe SkySettings Sky
    {
        get => sky;
        set
        {
            ArgumentNullException.ThrowIfNull(value);
            NSky n = new NSky
            {
                Size = (uint)sizeof(NSky),
                Mode = value.Mode switch { SkyMode.Gradient => 0u, SkyMode.Environment => 1u, _ => 2u },
                Zenith = Interop.Native.FromVector3(value.Zenith),
                Blur = value.Blur,
                Intensity = value.Intensity,
                Rotation = value.Rotation,
                Environment = value.Mode == SkyMode.Environment ? (value.Environment ?? session.Graphics.DefaultEnvironment).Handle : 0,
                Horizon = Interop.Native.FromVector3(value.Horizon ?? Vector3.Zero),
                HasHorizon = Interop.Native.Flag(value.Horizon.HasValue),
                SunDisc = Interop.Native.Flag(value.SunDisc),
            };
            NativeCall.Check(NativeMethods.cbhmd_sky_set(session.Native, &n), "Setting the sky");
            sky = value;
        }
    }

    /// <summary>The fog (sent on assignment; null: no fog).</summary>
    public unsafe Fog Fog
    {
        get => fog;
        set
        {
            NFog n = value == null
                ? new NFog { Enabled = 0, Color = new NVec3 { X = 0.56f, Y = 0.65f, Z = 0.74f }, Start = 0f, End = 1f }
                : new NFog { Enabled = 1, Color = new NVec3 { X = value.Color.R, Y = value.Color.G, Z = value.Color.B }, Start = value.Start, End = value.End, MaxAmount = value.MaxAmount };
            NativeCall.Check(NativeMethods.cbhmd_fog_set(session.Native, &n), "Setting the fog");
            fog = value;
        }
    }

    /// <summary>The ground drawn (a command; null: none). Switching between grounds made at the start costs nothing.</summary>
    public Ground Ground
    {
        get => ground;
        set
        {
            if (value != null)
            {
                value.ThrowIfDisposed();
            }

            NativeCall.Check(NativeMethods.cbhmd_ground_use(session.Native, value?.Handle ?? 0), "Choosing the ground");
            ground = value;
        }
    }

    /// <summary>A colour over the whole view (sent on assignment; null: none). At amount 1 the scene is not drawn.</summary>
    public FadeSettings Fade
    {
        get => fade;
        set
        {
            NVec4 n = value == null ? default : new NVec4 { X = value.Color.R, Y = value.Color.G, Z = value.Color.B, W = Math.Clamp(value.Amount, 0f, 1f) };
            NativeCall.Check(NativeMethods.cbhmd_fade_set(session.Native, n), "Setting the fade");
            fade = value;
        }
    }

    /// <summary>
    /// The tone mapping (sent on assignment): every operator is drawn; <see cref="Graphics.ToneMapping.Hdr"/> puts the
    /// scene on the HDR path (a half-float target and a tone pass: about +0.8 ms for both eyes on the development GPU).
    /// </summary>
    public ToneMapping ToneMapping
    {
        get => toneMapping;
        set
        {
            ArgumentNullException.ThrowIfNull(value);
            NativeCall.Check(NativeMethods.cbhmd_tone_mapping_set(session.Native, (uint)value.Operator, value.Exposure, Interop.Native.Flag(value.Hdr)), "Setting the tone mapping");
            toneMapping = value;
        }
    }

    /// <summary>
    /// Bloom: what is brighter than its threshold spreads a soft halo (sent on assignment; null, the default, is off and
    /// costs nothing). It puts the scene on the HDR path: about 3.8 ms for both eyes at full resolution on the
    /// development GPU, plus 0.8 ms for the HDR path.
    /// </summary>
    public BloomSettings Bloom
    {
        get => bloom;
        set
        {
            NativeCall.Check(
                value == null
                    ? NativeMethods.cbhmd_bloom_set(session.Native, 0, 1.5f, 0.25f, 0.8f, 6)
                    : NativeMethods.cbhmd_bloom_set(session.Native, 1, value.Threshold, value.SoftKnee, value.Intensity, value.Radius),
                "Setting bloom");
            bloom = value;
        }
    }

    /// <summary>
    /// The environment the water reflects where its screen-space reflections find nothing (a command; null, the
    /// default: the sky's colours). Not owned.
    /// </summary>
    public EnvironmentMap WaterReflectionEnvironment
    {
        get => waterReflectionEnvironment;
        set
        {
            value?.ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_water_reflection_environment_set(session.Native, value?.Handle ?? 0), "Setting the water's reflection environment");
            waterReflectionEnvironment = value;
        }
    }

    /// <summary>The render quality (sent on assignment).</summary>
    public unsafe RenderQuality Quality
    {
        get => quality;
        set
        {
            ArgumentNullException.ThrowIfNull(value);
            NQuality n = new NQuality
            {
                Size = (uint)sizeof(NQuality),
                DrawDistance = value.DrawDistance,
                AnimationDistance = value.AnimationDistance,
                LodDistanceScale = value.LodDistanceScale,
                NormalMaps = Interop.Native.Flag(value.NormalMaps),
                Specular = Interop.Native.Flag(value.Specular),
                DepthPrepass = Interop.Native.Flag(value.DepthPrepass),
                FrustumCulling = Interop.Native.Flag(value.FrustumCulling),
                TwoPassDoubleSided = Interop.Native.Flag(value.TwoPassDoubleSided),
                SortBlendedByCurrentPose = Interop.Native.Flag(value.SortBlendedByCurrentPose),
                HiddenAreaMask = Interop.Native.Flag(value.HiddenAreaMask),
            };
            NativeCall.Check(NativeMethods.cbhmd_quality_set(session.Native, &n), "Setting the render quality");
            quality = value;
        }
    }

    /// <summary>A manual comfort vignette, 0 to 1, added to locomotion's (a command). Default 0.</summary>
    public float Vignette
    {
        get => vignette;
        set
        {
            float v = Math.Clamp(value, 0f, 1f);
            NativeCall.Check(NativeMethods.cbhmd_vignette_set(session.Native, v), "Setting the vignette");
            vignette = v;
        }
    }

    /// <summary>Places a mesh with a material at <paramref name="world"/>: in the scene from now on until disposed.</summary>
    /// <param name="mesh">The mesh.</param>
    /// <param name="material">The material.</param>
    /// <param name="world">Model to world.</param>
    /// <returns>The mesh instance.</returns>
    public MeshInstance CreateMeshInstance(Mesh mesh, LitMaterial material, Matrix4x4 world)
    {
        ArgumentNullException.ThrowIfNull(mesh);
        ArgumentNullException.ThrowIfNull(material);
        mesh.ThrowIfDisposed();
        material.ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_instance_create_mesh(session.Native, mesh.Handle, material.Handle, NMat4.From(world), 1u, out ulong handle), "Creating a mesh instance");
        return new MeshInstance(session, handle, mesh, material, world);
    }

    /// <summary>
    /// Adds a level-of-detail object (constructed as in source A) to the scene: it is drawn from now on until disposed,
    /// and its levels' instances are drawn only through it.
    /// </summary>
    /// <param name="lod">The level-of-detail object.</param>
    public void Add(LodInstance lod)
    {
        ArgumentNullException.ThrowIfNull(lod);
        lod.AddTo(session);
    }

    /// <summary>
    /// A glow layer is in the scene from its creation (<see cref="GraphicsContext.CreateGlowLayer"/>) until it is
    /// disposed: this only makes it visible again (source A's code that adds it compiles and does the right thing).
    /// </summary>
    /// <param name="layer">The glow layer.</param>
    public void Add(GlowLayer layer)
    {
        ArgumentNullException.ThrowIfNull(layer);
        layer.Visible = true;
    }

    /// <summary>
    /// A particle system is in the scene from its creation (<see cref="GraphicsContext.CreateParticleSystem"/>) until it
    /// is disposed: this only makes it visible again.
    /// </summary>
    /// <param name="system">The particle system.</param>
    public void Add(ParticleSystem system)
    {
        ArgumentNullException.ThrowIfNull(system);
        system.Visible = true;
    }

    /// <summary>
    /// Adds a water surface (constructed as in source A) to the scene: it is drawn from now on until disposed; its
    /// property changes are sent by <see cref="WaterSurface.Commit"/>. Water is the scene's most expensive feature (see
    /// <see cref="WaterSurface"/>).
    /// </summary>
    /// <param name="surface">The water surface.</param>
    /// <exception cref="InvalidOperationException">It is already in a scene.</exception>
    public void Add(WaterSurface surface)
    {
        ArgumentNullException.ThrowIfNull(surface);
        surface.AddTo(session);
    }

    /// <summary>
    /// The nearest thing <paramref name="ray"/> hits, as the last frame drew the scene: a <see cref="PanelHit"/> (by the
    /// panels' rectangles, with the pixel) or an <see cref="InstanceHit"/> (by the instances' world culling BOUNDS, not
    /// their triangles; a level of detail reports its first level's instance); null when it hits nothing. Synchronous:
    /// it never waits for the frame loop. THE FIRST CALL of a session switches the publication of what rays can hit on
    /// (a few microseconds a frame from then on), so it answers from the next frame (until then: null).
    /// </summary>
    /// <param name="ray">The ray (for example <c>new Ray(pose.Position, pose.Forward)</c>).</param>
    /// <param name="targets">What it is tested against.</param>
    /// <returns>The nearest hit, or null.</returns>
    public unsafe RayHit RayCast(Ray ray, RayTargets targets = RayTargets.Panels | RayTargets.Instances)
    {
        NRayHit hit = default;
        int status = NativeMethods.cbhmd_ray_cast(session.Native, Interop.Native.FromVector3(ray.Origin), Interop.Native.FromVector3(ray.Direction), (uint)targets, &hit);
        rayTablePublished = true;
        NativeCall.Check(status, "Casting a ray");
        Vector3 point = Interop.Native.ToVector3(hit.Point);
        return hit.Kind switch
        {
            1 => new PanelHit(session.FindPanel(hit.Handle), new Vector2(hit.Pixel.X, hit.Pixel.Y), point, hit.Distance),
            2 => new InstanceHit(session.FindTracked(hit.Handle), point, hit.Distance),
            _ => null,
        };
    }

    /// <summary>True once <see cref="RayCast"/> was called (the native side publishes what rays can hit from then on).</summary>
    internal bool RayTablePublished => rayTablePublished;
}
