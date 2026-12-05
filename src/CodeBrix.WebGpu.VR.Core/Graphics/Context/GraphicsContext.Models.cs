using System;
using System.Collections.Generic;
using System.IO;
using CodeBrix.WebGpu.VR.Graphics.Loading;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

public sealed partial class GraphicsContext
{
    /// <summary>
    /// Loads a glTF 2.0 model (.gltf with its files, or .glb) on the CALLING thread: CodeBrix.Graphics3D.Gltf2 reads
    /// it, the model's meshes, materials, nodes, skins, morph targets and clips are built, CodeBrix.Imaging decodes its
    /// textures, and the result crosses to the native library as one model-data blob; the native side uploads it on a
    /// loading thread (paced by <see cref="ModelLoadOptions.UploadPace"/>) and the model is <see cref="Model.IsReady"/>
    /// from then on. The returned model is complete on the C# side at once.
    /// </summary>
    /// <param name="path">The .gltf or .glb file.</param>
    /// <param name="options">The options (null: the defaults).</param>
    /// <returns>The model.</returns>
    /// <exception cref="InvalidDataException">The file is not a glTF 2.0 model the reader accepts (the message says why).</exception>
    public Model LoadModel(string path, ModelLoadOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(path);
        return LoadModels(new[] { path }, options)[0];
    }

    /// <summary>
    /// Loads a glTF 2.0 model from a stream (see <see cref="LoadModel(string, ModelLoadOptions)"/>); external files
    /// are resolved against <paramref name="baseDirectory"/>.
    /// </summary>
    /// <param name="stream">The .glb or .gltf bytes.</param>
    /// <param name="baseDirectory">Where its external files are, or null.</param>
    /// <param name="options">The options (null: the defaults).</param>
    /// <returns>The model.</returns>
    /// <exception cref="InvalidDataException">The bytes are not a glTF 2.0 model the reader accepts.</exception>
    public Model LoadModel(Stream stream, string baseDirectory = null, ModelLoadOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(stream);
        ThrowIfClosed();
        ModelImportResult result = ModelImport.Load(new[] { ModelImportSource.FromStream(stream, baseDirectory, options?.Label ?? "model") }, options);
        return CreateModels(result, options)[0];
    }

    /// <summary>
    /// Loads several glTF models in one go (VR addition): textures they share (the same file in the same colour space)
    /// are decoded, sent and kept on the GPU ONCE - load a tree with its distant twin, or a set of props, together.
    /// Otherwise as <see cref="LoadModel(string, ModelLoadOptions)"/>.
    /// </summary>
    /// <param name="paths">The files.</param>
    /// <param name="options">The options for all of them (null: the defaults).</param>
    /// <returns>The models, in the order of <paramref name="paths"/>.</returns>
    public IReadOnlyList<Model> LoadModels(IReadOnlyList<string> paths, ModelLoadOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(paths);
        ThrowIfClosed();
        List<ModelImportSource> sources = new List<ModelImportSource>();
        foreach (string p in paths)
        {
            sources.Add(ModelImportSource.FromFile(p));
        }

        return CreateModels(ModelImport.Load(sources, options), options);
    }

    /// <summary>Hands an imported blob to the native library and wraps its models.</summary>
    internal unsafe IReadOnlyList<Model> CreateModels(ModelImportResult result, ModelLoadOptions options)
    {
        NModelOptions o = new NModelOptions { Size = (uint)sizeof(NModelOptions) };
        if (options?.UploadPace != null)
        {
            o.UploadBytesPerStep = (ulong)Math.Max(1, options.UploadPace.BytesPerStep);
            o.UploadPauseMs = (uint)Math.Clamp(options.UploadPace.Pause.TotalMilliseconds, 0, uint.MaxValue);
        }

        int n = result.Models.Count;
        ulong[] handles = new ulong[n];
        fixed (byte* blob = result.Blob)
        fixed (ulong* h = handles)
        {
            if (n == 1)
            {
                NativeCall.Check(NativeMethods.cbhmd_model_create(Session.Native, blob, (ulong)result.Blob.Length, &o, out handles[0]), "Creating a model");
            }
            else
            {
                uint count = 0;
                NativeCall.Check(NativeMethods.cbhmd_model_set_create(Session.Native, blob, (ulong)result.Blob.Length, &o, h, (uint)n, &count), "Creating models");
            }
        }

        Model[] models = new Model[n];
        for (int i = 0; i < n; i++)
        {
            models[i] = new Model(Session, handles[i], result.Models[i]);
        }

        return models;
    }

    /// <summary>
    /// Makes a ground and keeps it on the GPU without drawing it; <c>Scene.Ground = ground</c> switches to it at no
    /// cost (VR addition).
    /// </summary>
    /// <param name="settings">What it is.</param>
    /// <returns>The ground.</returns>
    /// <exception cref="ArgumentException">A texture is one of a model's.</exception>
    public unsafe Ground CreateGround(GroundSettings settings)
    {
        ArgumentNullException.ThrowIfNull(settings);
        ThrowIfClosed();
        NGround g = new NGround
        {
            Size = (uint)sizeof(NGround),
            PatchSize = settings.PatchSize,
            Center = new NVec2 { X = settings.Center.X, Y = settings.Center.Y },
            Side = settings.Size,
            Height = settings.Height,
            Primary = GroundMaterialOf(settings.Primary ?? new GroundMaterial()),
            HasSecondary = Interop.Native.Flag(settings.Secondary != null),
        };
        if (settings.Secondary != null)
        {
            g.Secondary = GroundMaterialOf(settings.Secondary);
        }

        NativeCall.Check(NativeMethods.cbhmd_ground_create(Session.Native, &g, out ulong handle), "Creating a ground");
        return new Ground(Session, handle, settings);
    }

    private static NGroundMaterial GroundMaterialOf(GroundMaterial m)
    {
        static ulong Of(GpuTexture t)
        {
            if (t != null && t.IsModelTexture)
            {
                throw new ArgumentException("A model's texture cannot be a ground's texture.");
            }

            return t?.Handle ?? 0;
        }

        return new NGroundMaterial
        {
            BaseColor = Of(m.BaseColor),
            Normal = Of(m.Normal),
            Arm = Of(m.Arm),
            Tint = new NVec3 { X = m.Tint.R, Y = m.Tint.G, Z = m.Tint.B },
            TileSize = m.TileSize,
        };
    }
}
