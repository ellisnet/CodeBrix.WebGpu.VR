using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using CodeBrix.WebGpu.VR.Graphics.Cbmd;
using Schema = CodeBrix.Graphics3D.Gltf2.Schema2;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// Converts a glTF document read by CodeBrix.Graphics3D.Gltf2 into the CPU side of a <see cref="Model" />
/// (<see cref="ModelContent" />): one pass over the primitives packs every vertex into one <see cref="ModelVertex" />
/// array and every index into one array (16-bit when every primitive has at most 65 536 vertices), images are decoded
/// by CodeBrix.Imaging (in parallel) once per colour space into the load's <see cref="SharedTextures" />, samplers are
/// shared by content, and animations are decoded into packed per-channel arrays. Nothing here touches a GPU: the
/// content then becomes model data (<see cref="CbmdConversion" />) that crosses to the native library in one blob.
/// </summary>
internal static class GltfModelLoader
{
    /// <summary>Compact JSON with the text kept as written ("ö", "&lt;", "&amp;" unescaped), like the Rust side's serde_json.</summary>
    private static readonly JsonSerializerOptions CompactJson = new JsonSerializerOptions
    {
        WriteIndented = false,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    /// <summary>
    /// A node's <c>extras</c> as compact JSON text: object members in ordinal order at every depth, fractional numbers
    /// in their shortest round-trip spelling (the Rust side's <c>node_extras</c> text); null for no extras or JSON null.
    /// The document's own JSON node is only read, never handed out.
    /// </summary>
    /// <param name="extras">The node's extras, or null.</param>
    /// <returns>The JSON text, or null.</returns>
    internal static string ExtrasText(JsonNode extras)
    {
        if (extras == null) return null;
        return Canonical(extras).ToJsonString(CompactJson);
    }

    private static JsonNode Canonical(JsonNode node)
    {
        switch (node)
        {
            case null:
                return null;
            case JsonObject members:
            {
                JsonObject sorted = new JsonObject();
                foreach (KeyValuePair<string, JsonNode> member in members.OrderBy(member => member.Key, StringComparer.Ordinal)) sorted[member.Key] = Canonical(member.Value);
                return sorted;
            }

            case JsonArray items:
            {
                JsonArray copy = new JsonArray();
                foreach (JsonNode item in items) copy.Add(Canonical(item));
                return copy;
            }

            default:
            {
                string text = node.ToJsonString(CompactJson);
                using JsonDocument document = JsonDocument.Parse(text);
                if (document.RootElement.ValueKind != JsonValueKind.Number || text.IndexOfAny(new[] { '.', 'e', 'E' }) < 0) return JsonNode.Parse(text);
                string shortest = document.RootElement.GetDouble().ToString("R", CultureInfo.InvariantCulture);
                if (shortest.IndexOfAny(new[] { '.', 'E', 'e' }) < 0) shortest += ".0";
                return JsonNode.Parse(shortest);
            }
        }
    }

    /// <summary>The size a texture of <paramref name="width" /> x <paramref name="height" /> is stored at: halved on both sides until both fit <paramref name="max" /> (0 = no limit; the Rust side's fitted_size).</summary>
    /// <param name="width">The image width.</param>
    /// <param name="height">The image height.</param>
    /// <param name="max">The largest side allowed, or 0.</param>
    /// <returns>The stored size.</returns>
    internal static (int Width, int Height) FittedSize(int width, int height, int max)
    {
        int w = width;
        int h = height;
        if (max > 0)
        {
            while ((w > max || h > max) && w > 1 && h > 1)
            {
                w = Math.Max(w / 2, 1);
                h = Math.Max(h / 2, 1);
            }
        }

        return (w, h);
    }

    /// <summary>The <c>{i}</c> of a <c>/nodes/{i}/...</c> animation pointer, or -1.</summary>
    /// <param name="pointer">The pointer text.</param>
    /// <returns>The node index, or -1.</returns>
    internal static int NodeIndexOf(string pointer)
    {
        const string prefix = "/nodes/";
        if (pointer == null || !pointer.StartsWith(prefix, StringComparison.Ordinal)) return -1;
        int end = pointer.IndexOf('/', prefix.Length);
        if (end < 0) end = pointer.Length;
        return int.TryParse(pointer.AsSpan(prefix.Length, end - prefix.Length), NumberStyles.None, CultureInfo.InvariantCulture, out int index) ? index : -1;
    }

    /// <summary>Builds the CPU side of a model.</summary>
    /// <param name="root">The glTF document.</param>
    /// <param name="name">The model name.</param>
    /// <param name="sourcePath">The full path of the file, or null.</param>
    /// <param name="baseDirectory">The folder external images resolve against (for sharing them), or null.</param>
    /// <param name="options">The options.</param>
    /// <param name="validationWarning">A warning from reading the document (validation skipped), or null.</param>
    /// <param name="textures">The textures of the load (shared by its models).</param>
    /// <returns>The model's content.</returns>
    public static ModelContent Load(Schema.ModelRoot root, string name, string sourcePath, string baseDirectory, ModelLoadOptions options, string validationWarning, SharedTextures textures)
    {
        Builder builder = new Builder(root, name, sourcePath, baseDirectory, options, textures);
        if (validationWarning != null) builder.Warn(validationWarning);
        return builder.Build();
    }

    private sealed class Builder
    {
        private readonly Schema.ModelRoot root;
        private readonly string name;
        private readonly string sourcePath;
        private readonly string baseDirectory;
        private readonly ModelLoadOptions options;
        private readonly SharedTextures sharedTextures;
        private readonly List<string> warnings = new List<string>();
        private readonly Dictionary<(int Texture, TextureColorSpace Space), GpuTexture> textures = new Dictionary<(int, TextureColorSpace), GpuTexture>();
        private readonly Dictionary<(int Image, TextureColorSpace Space), GpuTexture> imageTextures = new Dictionary<(int, TextureColorSpace), GpuTexture>();
        private readonly List<GpuTexture> distinctTextures = new List<GpuTexture>();
        private readonly Dictionary<(AddressMode U, AddressMode V, FilterMode Mag, FilterMode Min, MipmapFilterMode Mip, bool NoMips), SamplerDescription> samplers = new Dictionary<(AddressMode, AddressMode, FilterMode, FilterMode, MipmapFilterMode, bool), SamplerDescription>();
        private readonly List<SamplerDescription> distinctSamplers = new List<SamplerDescription>();
        private ModelVertex[] vertices = new ModelVertex[1024];
        private uint[] indices = new uint[4096];
        private ModelSkinVertex[] skinVertices = Array.Empty<ModelSkinVertex>();
        private int vertexCount;
        private int indexCount;
        private int skinCount;
        private int largestPrimitive;

        public Builder(Schema.ModelRoot root, string name, string sourcePath, string baseDirectory, ModelLoadOptions options, SharedTextures sharedTextures)
        {
            this.root = root;
            this.name = name;
            this.sourcePath = sourcePath;
            this.baseDirectory = baseDirectory;
            this.options = options;
            this.sharedTextures = sharedTextures;
        }

        public void Warn(string warning) => warnings.Add(warning);

        public ModelContent Build()
        {
            ModelContent content = new ModelContent { Name = name, Label = options.Label ?? name, SourcePath = sourcePath };
            ModelNode[] nodes = ReadNodes(out int[] rootNodes, out int[] order);
            content.Nodes = nodes;
            content.RootNodes = rootNodes;
            content.NodeOrder = order;

            if (options.LoadTextures) LoadTextures();
            ModelMaterial[] materials = new ModelMaterial[root.LogicalMaterials.Count];
            for (int index = 0; index < materials.Length; index++) materials[index] = ReadMaterial(root.LogicalMaterials[index]);
            content.Materials = materials;
            content.DefaultMaterial = new ModelMaterial(-1, "default");

            ModelMesh[] meshes = new ModelMesh[root.LogicalMeshes.Count];
            for (int index = 0; index < meshes.Length; index++) meshes[index] = ReadMesh(root.LogicalMeshes[index], materials, content.DefaultMaterial);
            content.Meshes = meshes;
            Pack(content);

            content.Skins = ReadSkins();
            content.Animations = ReadAnimations();
            content.Textures = distinctTextures.ToArray();
            int[] setTextures = new int[content.Textures.Length];
            for (int index = 0; index < setTextures.Length; index++) setTextures[index] = sharedTextures.IndexOf(content.Textures[index]);
            content.SetTextures = setTextures;
            content.Samplers = distinctSamplers.ToArray();

            List<ModelDrawItem> draws = new List<ModelDrawItem>();
            int[] morphOffsets = new int[nodes.Length];
            int morphCount = 0;
            foreach (int node in order)
            {
                morphOffsets[node] = -1;
                ModelNode data = nodes[node];
                if (data.MeshIndex < 0 || data.MeshIndex >= meshes.Length) continue;
                ModelMesh mesh = meshes[data.MeshIndex];
                if (mesh.MorphTargetCount > 0)
                {
                    data.DefaultMorphWeights = NodeMorphWeights(root.LogicalNodes[node], mesh.MorphTargetCount);
                    morphOffsets[node] = morphCount;
                    morphCount += mesh.MorphTargetCount;
                }

                if (!data.InScene) continue;
                for (int primitive = 0; primitive < mesh.Primitives.Count; primitive++) draws.Add(new ModelDrawItem(node, mesh.Index, primitive));
            }

            content.DrawItems = draws.ToArray();
            content.MorphWeightOffsets = morphOffsets;
            content.MorphWeightCount = morphCount;
            content.Warnings = warnings.ToArray();
            return content;
        }

        private ModelNode[] ReadNodes(out int[] rootNodes, out int[] order)
        {
            IReadOnlyList<Schema.Node> source = root.LogicalNodes;
            ModelNode[] nodes = new ModelNode[source.Count];
            for (int index = 0; index < nodes.Length; index++)
            {
                Schema.Node node = source[index];
                ModelNode data = new ModelNode(index, node.Name);
                CodeBrix.Graphics3D.Gltf2.Transforms.AffineTransform local = node.LocalTransform;
                if (local.TryDecompose(out Vector3 scale, out Quaternion rotation, out Vector3 translation))
                {
                    data.DefaultTransform = new NodeTransform(translation, NormalizeOrIdentity(rotation), scale);
                    data.LocalMatrix = data.DefaultTransform.ToMatrix();
                }
                else
                {
                    data.HasFixedMatrix = true;
                    data.LocalMatrix = local.Matrix;
                }

                data.ExtrasJson = ExtrasText(node.Extras);
                data.MeshIndex = node.Mesh?.LogicalIndex ?? -1;
                data.SkinIndex = node.Skin?.LogicalIndex ?? -1;
                nodes[index] = data;
            }

            for (int index = 0; index < nodes.Length; index++)
            {
                List<int> children = new List<int>();
                foreach (Schema.Node child in source[index].VisualChildren)
                {
                    children.Add(child.LogicalIndex);
                    nodes[child.LogicalIndex].Parent = index;
                }

                nodes[index].Children = children.ToArray();
            }

            Schema.Scene scene = root.DefaultScene ?? (root.LogicalScenes.Count > 0 ? root.LogicalScenes[0] : null);
            List<int> roots = new List<int>();
            if (scene != null)
            {
                foreach (Schema.Node node in scene.VisualChildren) roots.Add(node.LogicalIndex);
            }
            else
            {
                for (int index = 0; index < nodes.Length; index++)
                {
                    if (nodes[index].Parent < 0) roots.Add(index);
                }
            }

            rootNodes = roots.ToArray();
            Stack<int> pending = new Stack<int>(rootNodes);
            while (pending.Count > 0)
            {
                ModelNode node = nodes[pending.Pop()];
                if (node.InScene) continue;
                node.InScene = true;
                foreach (int child in node.Children) pending.Push(child);
            }

            List<int> ordered = new List<int>(nodes.Length);
            bool[] visited = new bool[nodes.Length];
            Queue<int> queue = new Queue<int>();
            for (int index = 0; index < nodes.Length; index++)
            {
                if (nodes[index].Parent >= 0) continue;
                queue.Enqueue(index);
                while (queue.Count > 0)
                {
                    int node = queue.Dequeue();
                    if (visited[node]) continue;
                    visited[node] = true;
                    ordered.Add(node);
                    foreach (int child in nodes[node].Children) queue.Enqueue(child);
                }
            }

            order = ordered.ToArray();
            return nodes;
        }

        private static float[] NodeMorphWeights(Schema.Node node, int count)
        {
            float[] weights = new float[count];
            IReadOnlyList<float> source = node.MorphWeights;
            if (source != null)
            {
                for (int index = 0; index < Math.Min(count, source.Count); index++) weights[index] = source[index];
            }

            return weights;
        }

        private void LoadTextures()
        {
            HashSet<(int Texture, TextureColorSpace Space)> wanted = new HashSet<(int, TextureColorSpace)>();
            TextureColorSpace colorSpace = options.ColorTexturesSrgb ? TextureColorSpace.Srgb : TextureColorSpace.Linear;
            foreach (Schema.Material material in root.LogicalMaterials)
            {
                foreach (Schema.MaterialChannel channel in material.Channels)
                {
                    Schema.Texture texture = channel.Texture;
                    if (texture == null) continue;
                    wanted.Add((texture.LogicalIndex, IsColorChannel(channel.Key) ? colorSpace : TextureColorSpace.Linear));
                }
            }

            List<(int Image, TextureColorSpace Space, string CacheKey, ReadOnlyMemory<byte> Bytes, string What, string Name)> decodes = new List<(int, TextureColorSpace, string, ReadOnlyMemory<byte>, string, string)>();
            Dictionary<(int Texture, TextureColorSpace Space), (int Image, TextureColorSpace Space)> textureImages = new Dictionary<(int, TextureColorSpace), (int, TextureColorSpace)>();
            HashSet<(int, TextureColorSpace)> queued = new HashSet<(int, TextureColorSpace)>();
            foreach ((int textureIndex, TextureColorSpace space) in wanted)
            {
                Schema.Image image = ChooseImage(root.LogicalTextures[textureIndex]);
                if (image == null) continue;
                textureImages[(textureIndex, space)] = (image.LogicalIndex, space);
                if (!queued.Add((image.LogicalIndex, space))) continue;
                string cacheKey = CacheKey(image);
                if (cacheKey != null && sharedTextures.TryGet(cacheKey, space, out GpuTexture shared))
                {
                    imageTextures[(image.LogicalIndex, space)] = shared;
                    continue;
                }

                if (cacheKey != null && options.TextureCache != null && options.TextureCache.TryGet(cacheKey, space, options.Mipmaps, options.MaxTextureSize, out ModelTextureData cached))
                {
                    imageTextures[(image.LogicalIndex, space)] = sharedTextures.Add(cacheKey, space, cached);
                    continue;
                }

                decodes.Add((image.LogicalIndex, space, cacheKey, image.Content.Content, Describe(image), TextureName(image)));
            }

            ModelTextureData[] decoded = new ModelTextureData[decodes.Count];
            string[] failures = new string[decodes.Count];
            void DecodeOne(int index)
            {
                try
                {
                    byte[] pixels = TextureDecoder.Decode(decodes[index].Bytes, decodes[index].What, options.MaxTextureSize, out int width, out int height);
                    decoded[index] = new ModelTextureData
                    {
                        Name = name + " " + decodes[index].Name,
                        Width = width,
                        Height = height,
                        ColorSpace = decodes[index].Space == TextureColorSpace.Srgb ? CbmdColorSpace.Srgb : CbmdColorSpace.Linear,
                        Mipmaps = options.Mipmaps,
                        Pixels = pixels,
                    };
                }
                catch (InvalidDataException exception)
                {
                    failures[index] = exception.Message;
                }
            }

            if (options.DecodeTexturesInParallel && decodes.Count > 1) Parallel.For(0, decodes.Count, DecodeOne);
            else
            {
                for (int index = 0; index < decodes.Count; index++) DecodeOne(index);
            }

            for (int index = 0; index < decodes.Count; index++)
            {
                ModelTextureData texture = decoded[index];
                if (texture == null)
                {
                    warnings.Add(failures[index] + " The texture is left out.");
                    continue;
                }

                if (texture.Width > ModelDataFormat.MaxTextureDimension || texture.Height > ModelDataFormat.MaxTextureDimension)
                {
                    warnings.Add("The image " + decodes[index].What + " is " + texture.Width + " x " + texture.Height + " pixels, larger than the model data format's " + ModelDataFormat.MaxTextureDimension + " x " + ModelDataFormat.MaxTextureDimension + "; the texture is left out. Set ModelLoadOptions.MaxTextureSize or scale the image down.");
                    continue;
                }

                if (decodes[index].CacheKey != null && options.TextureCache != null) options.TextureCache.Add(decodes[index].CacheKey, decodes[index].Space, options.Mipmaps, options.MaxTextureSize, texture);
                imageTextures[(decodes[index].Image, decodes[index].Space)] = sharedTextures.Add(decodes[index].CacheKey, decodes[index].Space, texture);
            }

            foreach (KeyValuePair<(int Texture, TextureColorSpace Space), (int Image, TextureColorSpace Space)> pair in textureImages)
            {
                if (!imageTextures.TryGetValue(pair.Value, out GpuTexture texture)) continue;
                textures[pair.Key] = texture;
                if (!distinctTextures.Contains(texture)) distinctTextures.Add(texture);
            }
        }

        private Schema.Image ChooseImage(Schema.Texture texture)
        {
            Schema.Image primary = texture.PrimaryImage;
            if (primary != null && IsDecodable(primary)) return primary;
            Schema.Image fallback = texture.FallbackImage;
            if (fallback != null && IsDecodable(fallback)) return fallback;
            Schema.Image any = primary ?? fallback;
            warnings.Add("Texture " + texture.LogicalIndex + (any == null ? " has no image." : " uses " + Describe(any) + ", a format CodeBrix.Imaging cannot decode (KTX2, DDS and similar GPU formats are not supported); the texture is left out."));
            return null;
        }

        private static bool IsDecodable(Schema.Image image)
        {
            CodeBrix.Graphics3D.Gltf2.Memory.MemoryImage content = image.Content;
            if (content.IsEmpty) return false;
            return !content.IsKtx2 && !content.IsDds && !content.IsXnb;
        }

        private string CacheKey(Schema.Image image)
        {
            string hint = image.Content.SourcePath;
            if (string.IsNullOrEmpty(hint) || baseDirectory == null) return null;
            try
            {
                return Path.GetFullPath(Path.Combine(baseDirectory, hint));
            }
            catch (Exception exception) when (exception is ArgumentException or NotSupportedException or PathTooLongException)
            {
                return null;
            }
        }

        /// <summary>
        /// A texture's name in the model data: as <see cref="Describe" />, but an external file is named by its path
        /// relative to the model's folder (as the file names it), never by a full path of this machine.
        /// </summary>
        private string TextureName(Schema.Image image)
        {
            string hint = image.Content.SourcePath;
            if (!string.IsNullOrEmpty(hint) && baseDirectory != null && Path.IsPathRooted(hint))
            {
                try
                {
                    return "'" + Path.GetRelativePath(baseDirectory, hint).Replace('\\', '/') + "'";
                }
                catch (Exception exception) when (exception is ArgumentException or NotSupportedException or PathTooLongException)
                {
                }
            }

            return Describe(image);
        }

        private static string Describe(Schema.Image image)
        {
            string hint = image.Content.SourcePath;
            if (!string.IsNullOrEmpty(hint)) return "'" + hint + "'";
            return "image " + image.LogicalIndex + (string.IsNullOrEmpty(image.Name) ? string.Empty : " '" + image.Name + "'");
        }

        private static bool IsColorChannel(string key) => key is "BaseColor" or "Emissive" or "Diffuse" or "SpecularColor" or "SheenColor";

        private ModelMaterial ReadMaterial(Schema.Material material)
        {
            ModelMaterial result = new ModelMaterial(material.LogicalIndex, material.Name);
            List<string> approximated = new List<string>();
            result.AlphaMode = material.Alpha switch
            {
                Schema.AlphaMode.MASK => MaterialAlphaMode.Mask,
                Schema.AlphaMode.BLEND => MaterialAlphaMode.Blend,
                _ => MaterialAlphaMode.Opaque,
            };
            result.AlphaCutoff = material.AlphaCutoff;
            result.DoubleSided = material.DoubleSided;
            result.Unlit = material.Unlit;

            Schema.MaterialChannel? baseColor = material.FindChannel("BaseColor");
            if (baseColor.HasValue)
            {
                result.BaseColorFactor = ColorOf(baseColor.Value, Vector4.One);
                result.BaseColorTexture = Slot(baseColor.Value, true);
            }
            else
            {
                Schema.MaterialChannel? diffuse = material.FindChannel("Diffuse");
                if (diffuse.HasValue)
                {
                    result.BaseColorFactor = ColorOf(diffuse.Value, Vector4.One);
                    result.BaseColorTexture = Slot(diffuse.Value, true);
                    result.MetallicFactor = 0f;
                    approximated.Add("KHR_materials_pbrSpecularGlossiness");
                }
            }

            Schema.MaterialChannel? metallicRoughness = material.FindChannel("MetallicRoughness");
            if (metallicRoughness.HasValue)
            {
                result.MetallicFactor = Factor(metallicRoughness.Value, "MetallicFactor", 1f);
                result.RoughnessFactor = Factor(metallicRoughness.Value, "RoughnessFactor", 1f);
                result.MetallicRoughnessTexture = Slot(metallicRoughness.Value, false);
            }

            Schema.MaterialChannel? normal = material.FindChannel("Normal");
            if (normal.HasValue)
            {
                result.NormalTexture = Slot(normal.Value, false);
                result.NormalScale = Factor(normal.Value, "NormalScale", 1f);
            }

            Schema.MaterialChannel? occlusion = material.FindChannel("Occlusion");
            if (occlusion.HasValue)
            {
                result.OcclusionTexture = Slot(occlusion.Value, false);
                result.OcclusionStrength = Factor(occlusion.Value, "OcclusionStrength", 1f);
            }

            Schema.MaterialChannel? emissive = material.FindChannel("Emissive");
            if (emissive.HasValue)
            {
                Vector4 color = ColorOf(emissive.Value, new Vector4(0, 0, 0, 1));
                result.EmissiveFactor = new Vector3(color.X, color.Y, color.Z);
                result.EmissiveStrength = Factor(emissive.Value, "EmissiveStrength", 1f);
                result.EmissiveTexture = Slot(emissive.Value, true);
            }

            result.IndexOfRefraction = material.IndexOfRefraction;
            if (Math.Abs(result.IndexOfRefraction - 1.5f) > 1e-6f) approximated.Add("KHR_materials_ior");

            Schema.MaterialChannel? clearCoat = material.FindChannel("ClearCoat");
            if (clearCoat.HasValue)
            {
                result.ClearCoatFactor = Factor(clearCoat.Value, "ClearCoatFactor", 0f);
                Schema.MaterialChannel? clearCoatRoughness = material.FindChannel("ClearCoatRoughness");
                if (clearCoatRoughness.HasValue) result.ClearCoatRoughness = Factor(clearCoatRoughness.Value, "RoughnessFactor", 0f);
                approximated.Add("KHR_materials_clearcoat");
            }

            Schema.MaterialChannel? specularFactor = material.FindChannel("SpecularFactor");
            Schema.MaterialChannel? specularColor = material.FindChannel("SpecularColor");
            if (specularFactor.HasValue || specularColor.HasValue)
            {
                if (specularFactor.HasValue) result.SpecularFactor = Factor(specularFactor.Value, "SpecularFactor", 1f);
                if (specularColor.HasValue)
                {
                    Vector4 color = ColorOf(specularColor.Value, Vector4.One);
                    result.SpecularColor = new Vector3(color.X, color.Y, color.Z);
                }

                approximated.Add("KHR_materials_specular");
            }

            Schema.MaterialChannel? transmission = material.FindChannel("Transmission");
            if (transmission.HasValue)
            {
                result.TransmissionFactor = Factor(transmission.Value, "TransmissionFactor", 0f);
                approximated.Add("KHR_materials_transmission");
            }

            if (material.FindChannel("SheenColor").HasValue) approximated.Add("KHR_materials_sheen");
            if (material.FindChannel("VolumeThickness").HasValue) approximated.Add("KHR_materials_volume");
            if (material.FindChannel("Iridescence").HasValue) approximated.Add("KHR_materials_iridescence");
            if (material.FindChannel("Anisotropy").HasValue) approximated.Add("KHR_materials_anisotropy");
            if (material.FindChannel("DiffuseTransmissionFactor").HasValue) approximated.Add("KHR_materials_diffuse_transmission");
            if (approximated.Count > 0)
            {
                result.ApproximatedFeatures = approximated.ToArray();
                warnings.Add("Material " + material.LogicalIndex + (material.Name == null ? string.Empty : " '" + material.Name + "'") + " uses " + string.Join(", ", approximated) + " (captured, approximated when drawn).");
            }

            return result;
        }

        private ModelTextureSlot Slot(Schema.MaterialChannel channel, bool color)
        {
            Schema.Texture texture = channel.Texture;
            if (texture == null) return ModelTextureSlot.Empty;
            TextureColorSpace space = color && options.ColorTexturesSrgb ? TextureColorSpace.Srgb : TextureColorSpace.Linear;
            textures.TryGetValue((texture.LogicalIndex, space), out GpuTexture gpuTexture);
            int texCoord = channel.TextureCoordinate;
            Matrix3x2 transform = Matrix3x2.Identity;
            Schema.TextureTransform textureTransform = channel.TextureTransform;
            bool hasTransform = textureTransform != null;
            if (hasTransform)
            {
                transform = textureTransform.Matrix;
                if (textureTransform.TextureCoordinateOverride.HasValue) texCoord = textureTransform.TextureCoordinateOverride.Value;
            }

            if (texCoord > 1) warnings.Add("A texture uses TEXCOORD_" + texCoord + "; only TEXCOORD_0 and TEXCOORD_1 are loaded, so it samples TEXCOORD_0.");
            return new ModelTextureSlot(gpuTexture, gpuTexture == null ? null : SamplerFor(texture.Sampler), texCoord > 1 ? 0 : texCoord, transform, hasTransform, texture.LogicalIndex);
        }

        private SamplerDescription SamplerFor(Schema.TextureSampler sampler)
        {
            AddressMode u = sampler == null ? AddressMode.Repeat : Wrap(sampler.WrapS);
            AddressMode v = sampler == null ? AddressMode.Repeat : Wrap(sampler.WrapT);
            FilterMode mag = sampler != null && sampler.MagFilter == Schema.TextureInterpolationFilter.NEAREST ? FilterMode.Nearest : FilterMode.Linear;
            Schema.TextureMipMapFilter minFilter = sampler?.MinFilter ?? Schema.TextureMipMapFilter.DEFAULT;
            (FilterMode min, MipmapFilterMode mip, bool noMips) = minFilter switch
            {
                Schema.TextureMipMapFilter.NEAREST => (FilterMode.Nearest, MipmapFilterMode.Nearest, true),
                Schema.TextureMipMapFilter.LINEAR => (FilterMode.Linear, MipmapFilterMode.Nearest, true),
                Schema.TextureMipMapFilter.NEAREST_MIPMAP_NEAREST => (FilterMode.Nearest, MipmapFilterMode.Nearest, false),
                Schema.TextureMipMapFilter.LINEAR_MIPMAP_NEAREST => (FilterMode.Linear, MipmapFilterMode.Nearest, false),
                Schema.TextureMipMapFilter.NEAREST_MIPMAP_LINEAR => (FilterMode.Nearest, MipmapFilterMode.Linear, false),
                _ => (FilterMode.Linear, MipmapFilterMode.Linear, false),
            };
            if (samplers.TryGetValue((u, v, mag, min, mip, noMips), out SamplerDescription existing)) return existing;
            SamplerDescription created = new SamplerDescription
            {
                AddressMode = u,
                AddressModeU = u,
                AddressModeV = v,
                MagFilter = mag,
                MinFilter = min,
                MipmapFilter = mip,
                MaxLod = noMips ? 0f : 32f,
                Label = (options.Label ?? name) + " sampler",
            };
            samplers[(u, v, mag, min, mip, noMips)] = created;
            distinctSamplers.Add(created);
            return created;
        }

        private static AddressMode Wrap(Schema.TextureWrapMode mode) => mode switch
        {
            Schema.TextureWrapMode.CLAMP_TO_EDGE => AddressMode.ClampToEdge,
            Schema.TextureWrapMode.MIRRORED_REPEAT => AddressMode.MirrorRepeat,
            _ => AddressMode.Repeat,
        };

        private static Vector4 ColorOf(Schema.MaterialChannel channel, Vector4 fallback)
        {
            try
            {
                return channel.Color;
            }
            catch (InvalidOperationException)
            {
                return fallback;
            }
        }

        private static float Factor(Schema.MaterialChannel channel, string key, float fallback)
        {
            foreach (Schema.IMaterialParameter parameter in channel.Parameters)
            {
                if (parameter.Name == key && parameter.Value is float value) return value;
            }

            return fallback;
        }

        private ModelMesh ReadMesh(Schema.Mesh mesh, ModelMaterial[] materials, ModelMaterial defaultMaterial)
        {
            IReadOnlyList<float> weightsSource = mesh.MorphWeights;
            int morphCount = 0;
            foreach (Schema.MeshPrimitive primitive in mesh.Primitives) morphCount = Math.Max(morphCount, primitive.MorphTargetsCount);
            float[] defaultWeights = new float[morphCount];
            if (weightsSource != null)
            {
                for (int index = 0; index < Math.Min(morphCount, weightsSource.Count); index++) defaultWeights[index] = weightsSource[index];
            }

            List<ModelPrimitive> primitives = new List<ModelPrimitive>();
            foreach (Schema.MeshPrimitive primitive in mesh.Primitives)
            {
                ModelMaterial material = primitive.Material != null && primitive.Material.LogicalIndex < materials.Length ? materials[primitive.Material.LogicalIndex] : defaultMaterial;
                ModelPrimitive loaded = ReadPrimitive(mesh, primitive, material, defaultWeights);
                if (loaded == null) continue;
                loaded.Index = primitives.Count;
                primitives.Add(loaded);
            }

            return new ModelMesh(mesh.LogicalIndex, mesh.Name, primitives.ToArray(), defaultWeights);
        }

        private ModelPrimitive ReadPrimitive(Schema.Mesh mesh, Schema.MeshPrimitive primitive, ModelMaterial material, float[] defaultWeights)
        {
            string where = "Mesh " + mesh.LogicalIndex + (mesh.Name == null ? string.Empty : " '" + mesh.Name + "'") + " primitive " + primitive.LogicalIndex;
            Schema.PrimitiveType mode = primitive.DrawPrimitiveType;
            if (mode is not (Schema.PrimitiveType.TRIANGLES or Schema.PrimitiveType.TRIANGLE_STRIP or Schema.PrimitiveType.TRIANGLE_FAN))
            {
                warnings.Add(where + " draws " + mode + "; only triangles are supported, so it is left out.");
                return null;
            }

            Schema.Accessor positionAccessor = primitive.GetVertexAccessor("POSITION");
            if (positionAccessor == null || positionAccessor.Count == 0)
            {
                warnings.Add(where + " has no POSITION; it is left out.");
                return null;
            }

            int count = positionAccessor.Count;
            IList<Vector3> positions = positionAccessor.AsVector3Array();
            IList<Vector3> normals = primitive.GetVertexAccessor("NORMAL")?.AsVector3Array();
            IList<Vector4> tangents = primitive.GetVertexAccessor("TANGENT")?.AsVector4Array();
            IList<Vector2> uv0 = primitive.GetVertexAccessor("TEXCOORD_0")?.AsVector2Array();
            IList<Vector2> uv1 = primitive.GetVertexAccessor("TEXCOORD_1")?.AsVector2Array();
            IList<Vector4> colors = primitive.GetVertexAccessor("COLOR_0")?.AsColorArray(1f);
            IList<Vector4> joints = primitive.GetVertexAccessor("JOINTS_0")?.AsVector4Array();
            IList<Vector4> weights = primitive.GetVertexAccessor("WEIGHTS_0")?.AsVector4Array();

            uint[] local = ReadIndices(primitive, mode, count, where);
            if (local == null) return null;

            EnsureVertices(count);
            int baseVertex = vertexCount;
            Span<ModelVertex> span = vertices.AsSpan(baseVertex, count);
            Vector3 min = new Vector3(float.MaxValue);
            Vector3 max = new Vector3(float.MinValue);
            for (int index = 0; index < count; index++)
            {
                ref ModelVertex vertex = ref span[index];
                vertex.Position = positions[index];
                vertex.Normal = normals != null && index < normals.Count ? normals[index] : Vector3.Zero;
                vertex.Tangent = tangents != null && index < tangents.Count ? tangents[index] : Vector4.Zero;
                vertex.TexCoord0 = uv0 != null && index < uv0.Count ? uv0[index] : Vector2.Zero;
                vertex.TexCoord1 = uv1 != null && index < uv1.Count ? uv1[index] : Vector2.Zero;
                vertex.Color = colors != null && index < colors.Count ? colors[index] : Vector4.One;
            }

            ModelMorphTarget[] targets = ReadMorphTargets(primitive, count, defaultWeights, span);
            for (int index = 0; index < count; index++)
            {
                min = Vector3.Min(min, span[index].Position);
                max = Vector3.Max(max, span[index].Position);
            }

            Vector3[] centerShifts = MorphCenterShifts(span, targets, (min + max) * 0.5f);

            bool normalsGenerated = normals == null;
            if (normalsGenerated) GenerateNormals(span, local);
            bool tangentsGenerated = false;
            if (tangents == null && options.GenerateTangents && material.NormalTexture.IsPresent)
            {
                int set = material.NormalTexture.TexCoord;
                if ((set == 0 && uv0 != null) || (set == 1 && uv1 != null))
                {
                    GenerateTangents(span, local, set);
                    tangentsGenerated = true;
                }
                else
                {
                    warnings.Add(where + " has a normal map but no TEXCOORD_" + set + "; no tangents were generated.");
                }
            }

            int skinBase = -1;
            if (joints != null && weights != null)
            {
                skinBase = skinCount;
                EnsureSkin(count);
                for (int index = 0; index < count; index++)
                {
                    Vector4 joint = index < joints.Count ? joints[index] : Vector4.Zero;
                    Vector4 weight = index < weights.Count ? weights[index] : new Vector4(1, 0, 0, 0);
                    float sum = weight.X + weight.Y + weight.Z + weight.W;
                    weight = sum > 1e-8f ? weight / sum : new Vector4(1, 0, 0, 0);
                    skinVertices[skinCount + index] = new ModelSkinVertex
                    {
                        Joint0 = (ushort)Math.Clamp(joint.X, 0, ushort.MaxValue),
                        Joint1 = (ushort)Math.Clamp(joint.Y, 0, ushort.MaxValue),
                        Joint2 = (ushort)Math.Clamp(joint.Z, 0, ushort.MaxValue),
                        Joint3 = (ushort)Math.Clamp(joint.W, 0, ushort.MaxValue),
                        Weights = weight,
                    };
                }

                skinCount += count;
            }

            EnsureIndices(local.Length);
            uint firstIndex = (uint)indexCount;
            local.CopyTo(indices, indexCount);
            indexCount += local.Length;
            vertexCount += count;
            largestPrimitive = Math.Max(largestPrimitive, count);
            ModelPrimitive loaded = new ModelPrimitive
            {
                Material = material,
                FirstIndex = firstIndex,
                IndexCount = (uint)local.Length,
                BaseVertex = baseVertex,
                VertexCount = count,
                SkinBaseVertex = skinBase,
                BoundsMin = min,
                BoundsMax = max,
                HasVertexColors = colors != null,
                HasTexCoord1 = uv1 != null,
                HasTangents = tangents != null || tangentsGenerated,
                TangentsGenerated = tangentsGenerated,
                NormalsGenerated = normalsGenerated,
                MorphTargets = targets,
                MorphCenterShifts = centerShifts,
            };
            return loaded;
        }

        /// <summary>
        /// How far each morph target moves the centre of a primitive's bounds at weight 1, from the shape in the vertex
        /// buffer (the default weights applied): the centre of the bounds of (position + delta) minus
        /// <paramref name="center" />; zero for a target that moves no positions. The current-pose sort of blended parts
        /// adds these, scaled by an instance's weights (minus the baked ones), to the stored centre.
        /// </summary>
        /// <param name="vertices">The primitive's vertices as stored.</param>
        /// <param name="targets">Its morph targets.</param>
        /// <param name="center">The centre of the stored bounds.</param>
        /// <returns>One shift per target (empty without targets).</returns>
        private static Vector3[] MorphCenterShifts(ReadOnlySpan<ModelVertex> vertices, ModelMorphTarget[] targets, Vector3 center)
        {
            if (targets.Length == 0) return Array.Empty<Vector3>();
            Vector3[] shifts = new Vector3[targets.Length];
            for (int target = 0; target < targets.Length; target++)
            {
                ReadOnlySpan<Vector3> deltas = targets[target].PositionDeltas.Span;
                if (deltas.Length == 0 || vertices.Length == 0) continue;
                Vector3 min = new Vector3(float.MaxValue);
                Vector3 max = new Vector3(float.MinValue);
                for (int index = 0; index < vertices.Length; index++)
                {
                    Vector3 moved = vertices[index].Position + (index < deltas.Length ? deltas[index] : Vector3.Zero);
                    min = Vector3.Min(min, moved);
                    max = Vector3.Max(max, moved);
                }

                shifts[target] = ((min + max) * 0.5f) - center;
            }

            return shifts;
        }

        private uint[] ReadIndices(Schema.MeshPrimitive primitive, Schema.PrimitiveType mode, int count, string where)
        {
            Schema.Accessor accessor = primitive.IndexAccessor;
            uint[] raw;
            if (accessor == null)
            {
                raw = new uint[count];
                for (int index = 0; index < count; index++) raw[index] = (uint)index;
            }
            else
            {
                IList<uint> source = accessor.IsSparse ? accessor.AsIndexArray() : accessor.AsIndicesArray();
                raw = new uint[source.Count];
                source.CopyTo(raw, 0);
            }

            uint[] list = mode switch
            {
                Schema.PrimitiveType.TRIANGLE_STRIP => FromStrip(raw),
                Schema.PrimitiveType.TRIANGLE_FAN => FromFan(raw),
                _ => raw,
            };
            int usable = list.Length - (list.Length % 3);
            if (usable != list.Length)
            {
                warnings.Add(where + " has " + list.Length + " indices (not a multiple of 3); the incomplete triangle is dropped.");
                Array.Resize(ref list, usable);
            }

            foreach (uint index in list)
            {
                if (index >= count)
                {
                    warnings.Add(where + " has index " + index + " for " + count + " vertices; it is left out.");
                    return null;
                }
            }

            if (list.Length == 0)
            {
                warnings.Add(where + " has no triangles; it is left out.");
                return null;
            }

            return list;
        }

        private static uint[] FromStrip(uint[] strip)
        {
            if (strip.Length < 3) return Array.Empty<uint>();
            uint[] list = new uint[(strip.Length - 2) * 3];
            for (int index = 0; index < strip.Length - 2; index++)
            {
                bool even = (index & 1) == 0;
                list[(index * 3) + 0] = strip[index];
                list[(index * 3) + 1] = even ? strip[index + 1] : strip[index + 2];
                list[(index * 3) + 2] = even ? strip[index + 2] : strip[index + 1];
            }

            return list;
        }

        private static uint[] FromFan(uint[] fan)
        {
            if (fan.Length < 3) return Array.Empty<uint>();
            uint[] list = new uint[(fan.Length - 2) * 3];
            for (int index = 0; index < fan.Length - 2; index++)
            {
                list[(index * 3) + 0] = fan[index + 1];
                list[(index * 3) + 1] = fan[index + 2];
                list[(index * 3) + 2] = fan[0];
            }

            return list;
        }

        private static ModelMorphTarget[] ReadMorphTargets(Schema.MeshPrimitive primitive, int count, float[] defaultWeights, Span<ModelVertex> span)
        {
            int targets = primitive.MorphTargetsCount;
            if (targets == 0) return Array.Empty<ModelMorphTarget>();
            ModelMorphTarget[] result = new ModelMorphTarget[targets];
            bool changedNormals = false;
            for (int target = 0; target < targets; target++)
            {
                IReadOnlyDictionary<string, Schema.Accessor> accessors = primitive.GetMorphTargetAccessors(target);
                Vector3[] positions = Deltas(accessors, "POSITION", count);
                Vector3[] normals = Deltas(accessors, "NORMAL", count);
                Vector3[] tangents = Deltas(accessors, "TANGENT", count);
                result[target] = new ModelMorphTarget(positions, normals, tangents);
                float weight = target < defaultWeights.Length ? defaultWeights[target] : 0f;
                if (weight == 0f) continue;
                for (int index = 0; index < count; index++)
                {
                    ref ModelVertex vertex = ref span[index];
                    if (positions.Length > 0) vertex.Position += positions[index] * weight;
                    if (normals.Length > 0)
                    {
                        vertex.Normal += normals[index] * weight;
                        changedNormals = true;
                    }

                    if (tangents.Length > 0) vertex.Tangent += new Vector4(tangents[index] * weight, 0f);
                }
            }

            if (changedNormals)
            {
                for (int index = 0; index < count; index++)
                {
                    if (span[index].Normal.LengthSquared() > 0) span[index].Normal = Vector3.Normalize(span[index].Normal);
                }
            }

            return result;
        }

        private static Vector3[] Deltas(IReadOnlyDictionary<string, Schema.Accessor> accessors, string key, int count)
        {
            if (accessors == null || !accessors.TryGetValue(key, out Schema.Accessor accessor) || accessor == null) return Array.Empty<Vector3>();
            IList<Vector3> source = accessor.AsVector3Array();
            Vector3[] result = new Vector3[count];
            for (int index = 0; index < Math.Min(count, source.Count); index++) result[index] = source[index];
            return result;
        }

        private static void GenerateNormals(Span<ModelVertex> span, uint[] local)
        {
            for (int index = 0; index + 2 < local.Length; index += 3)
            {
                ref ModelVertex a = ref span[(int)local[index]];
                ref ModelVertex b = ref span[(int)local[index + 1]];
                ref ModelVertex c = ref span[(int)local[index + 2]];
                Vector3 face = Vector3.Cross(b.Position - a.Position, c.Position - a.Position);
                a.Normal += face;
                b.Normal += face;
                c.Normal += face;
            }

            for (int index = 0; index < span.Length; index++)
            {
                span[index].Normal = span[index].Normal.LengthSquared() > 1e-20f ? Vector3.Normalize(span[index].Normal) : Vector3.UnitY;
            }
        }

        private static void GenerateTangents(Span<ModelVertex> span, uint[] local, int set)
        {
            Vector3[] tangent = new Vector3[span.Length];
            Vector3[] bitangent = new Vector3[span.Length];
            for (int index = 0; index + 2 < local.Length; index += 3)
            {
                int i0 = (int)local[index];
                int i1 = (int)local[index + 1];
                int i2 = (int)local[index + 2];
                Vector2 t0 = set == 1 ? span[i0].TexCoord1 : span[i0].TexCoord0;
                Vector2 t1 = set == 1 ? span[i1].TexCoord1 : span[i1].TexCoord0;
                Vector2 t2 = set == 1 ? span[i2].TexCoord1 : span[i2].TexCoord0;
                Vector3 e1 = span[i1].Position - span[i0].Position;
                Vector3 e2 = span[i2].Position - span[i0].Position;
                float du1 = t1.X - t0.X;
                float du2 = t2.X - t0.X;
                float dv1 = -(t1.Y - t0.Y);
                float dv2 = -(t2.Y - t0.Y);
                float determinant = (du1 * dv2) - (du2 * dv1);
                if (MathF.Abs(determinant) < 1e-12f) continue;
                float inverse = 1f / determinant;
                Vector3 s = ((e1 * dv2) - (e2 * dv1)) * inverse;
                Vector3 t = ((e2 * du1) - (e1 * du2)) * inverse;
                tangent[i0] += s;
                tangent[i1] += s;
                tangent[i2] += s;
                bitangent[i0] += t;
                bitangent[i1] += t;
                bitangent[i2] += t;
            }

            for (int index = 0; index < span.Length; index++)
            {
                Vector3 n = span[index].Normal;
                Vector3 t = tangent[index] - (n * Vector3.Dot(n, tangent[index]));
                if (t.LengthSquared() < 1e-20f)
                {
                    Vector3 axis = MathF.Abs(n.X) < 0.9f ? Vector3.UnitX : Vector3.UnitY;
                    t = Vector3.Cross(n, Vector3.Cross(axis, n));
                }

                t = Vector3.Normalize(t);
                float handedness = Vector3.Dot(Vector3.Cross(n, t), bitangent[index]) < 0f ? -1f : 1f;
                span[index].Tangent = new Vector4(t, handedness);
            }
        }

        private void Pack(ModelContent content)
        {
            content.VertexCount = vertexCount;
            content.IndexCount = indexCount;
            content.Vertices = vertices.AsSpan(0, vertexCount).ToArray();
            content.Indices = indices.AsSpan(0, indexCount).ToArray();
            content.SkinVertices = skinVertices.AsSpan(0, skinCount).ToArray();
            content.WideIndices = vertexCount > 0 && largestPrimitive > 65536;
        }

        private ModelSkin[] ReadSkins()
        {
            IReadOnlyList<Schema.Skin> source = root.LogicalSkins;
            ModelSkin[] skins = new ModelSkin[source.Count];
            for (int index = 0; index < skins.Length; index++)
            {
                Schema.Skin skin = source[index];
                int count = skin.JointsCount;
                int[] joints = new int[count];
                Matrix4x4[] inverseBind = new Matrix4x4[count];
                for (int joint = 0; joint < count; joint++)
                {
                    (Schema.Node node, Matrix4x4 matrix) = skin.GetJoint(joint);
                    joints[joint] = node.LogicalIndex;
                    inverseBind[joint] = matrix;
                }

                skins[index] = new ModelSkin(index, skin.Name, joints, inverseBind, skin.Skeleton?.LogicalIndex ?? -1);
            }

            return skins;
        }

        private ModelAnimation[] ReadAnimations()
        {
            IReadOnlyList<Schema.Animation> source = root.LogicalAnimations;
            ModelAnimation[] animations = new ModelAnimation[source.Count];
            for (int index = 0; index < animations.Length; index++)
            {
                Schema.Animation animation = source[index];
                List<ModelAnimationChannel> channels = new List<ModelAnimationChannel>(animation.Channels.Count);
                foreach (Schema.AnimationChannel channel in animation.Channels)
                {
                    ModelAnimationChannel decoded = ReadChannel(animation, channel);
                    if (decoded != null) channels.Add(decoded);
                }

                animations[index] = new ModelAnimation(index, animation.Name, channels.ToArray());
            }

            return animations;
        }

        private ModelAnimationChannel ReadChannel(Schema.Animation animation, Schema.AnimationChannel channel)
        {
            string where = "Animation " + animation.LogicalIndex + (animation.Name == null ? string.Empty : " '" + animation.Name + "'") + " channel " + channel.LogicalIndex;
            Schema.PropertyPath property = channel.TargetNodePath;
            string pointer = channel.TargetPointerPath;
            if (property == Schema.PropertyPath.pointer)
            {
                warnings.Add(where + " targets '" + pointer + "' (KHR_animation_pointer); only node channels are loaded.");
                return null;
            }

            // TargetNode indexes the document's node list and throws for an index past its end (a file read without
            // validation, or a pointer the glTF library did not check), so the index is checked here first.
            int nodeIndex = NodeIndexOf(pointer);
            if (nodeIndex < 0 || nodeIndex >= root.LogicalNodes.Count)
            {
                warnings.Add(where + " targets '" + pointer + "', but the document has " + root.LogicalNodes.Count + " node(s); it is left out.");
                return null;
            }

            Schema.Node node = channel.TargetNode;
            if (node == null)
            {
                warnings.Add(where + " targets '" + pointer + "' (KHR_animation_pointer); only node channels are loaded.");
                return null;
            }

            List<float> times = new List<float>();
            List<float> values = new List<float>();
            AnimationInterpolation interpolation;
            AnimationPath path;
            int components;
            switch (property)
            {
                case Schema.PropertyPath.translation:
                case Schema.PropertyPath.scale:
                {
                    path = property == Schema.PropertyPath.translation ? AnimationPath.Translation : AnimationPath.Scale;
                    components = 3;
                    Schema.IAnimationSampler<Vector3> sampler = property == Schema.PropertyPath.translation ? channel.GetTranslationSampler() : channel.GetScaleSampler();
                    if (sampler == null) return Missing(where);
                    interpolation = Interpolation(sampler.InterpolationMode);
                    if (interpolation == AnimationInterpolation.CubicSpline)
                    {
                        foreach ((float key, (Vector3 inTangent, Vector3 value, Vector3 outTangent)) in sampler.GetCubicKeys())
                        {
                            times.Add(key);
                            Add(values, inTangent);
                            Add(values, value);
                            Add(values, outTangent);
                        }
                    }
                    else
                    {
                        foreach ((float key, Vector3 value) in sampler.GetLinearKeys())
                        {
                            times.Add(key);
                            Add(values, value);
                        }
                    }

                    break;
                }

                case Schema.PropertyPath.rotation:
                {
                    path = AnimationPath.Rotation;
                    components = 4;
                    Schema.IAnimationSampler<Quaternion> sampler = channel.GetRotationSampler();
                    if (sampler == null) return Missing(where);
                    interpolation = Interpolation(sampler.InterpolationMode);
                    if (interpolation == AnimationInterpolation.CubicSpline)
                    {
                        foreach ((float key, (Quaternion inTangent, Quaternion value, Quaternion outTangent)) in sampler.GetCubicKeys())
                        {
                            times.Add(key);
                            Add(values, inTangent);
                            Add(values, NormalizeOrIdentity(value));
                            Add(values, outTangent);
                        }
                    }
                    else
                    {
                        foreach ((float key, Quaternion value) in sampler.GetLinearKeys())
                        {
                            times.Add(key);
                            Add(values, NormalizeOrIdentity(value));
                        }
                    }

                    break;
                }

                default:
                {
                    path = AnimationPath.Weights;
                    Schema.IAnimationSampler<float[]> sampler = channel.GetMorphSampler();
                    if (sampler == null) return Missing(where);
                    interpolation = Interpolation(sampler.InterpolationMode);
                    components = 0;
                    if (interpolation == AnimationInterpolation.CubicSpline)
                    {
                        foreach ((float key, (float[] inTangent, float[] value, float[] outTangent)) in sampler.GetCubicKeys())
                        {
                            times.Add(key);
                            components = value.Length;
                            values.AddRange(inTangent);
                            values.AddRange(value);
                            values.AddRange(outTangent);
                        }
                    }
                    else
                    {
                        foreach ((float key, float[] value) in sampler.GetLinearKeys())
                        {
                            times.Add(key);
                            components = value.Length;
                            values.AddRange(value);
                        }
                    }

                    break;
                }
            }

            int perKey = interpolation == AnimationInterpolation.CubicSpline ? 3 : 1;
            if (times.Count == 0 || components <= 0 || values.Count != times.Count * perKey * components)
            {
                warnings.Add(where + " has " + values.Count + " output values for " + times.Count + " keys; it is left out.");
                return null;
            }

            return new ModelAnimationChannel(node.LogicalIndex, path, interpolation, times.ToArray(), values.ToArray(), components);
        }

        private ModelAnimationChannel Missing(string where)
        {
            warnings.Add(where + " has no sampler; it is left out.");
            return null;
        }

        private static AnimationInterpolation Interpolation(Schema.AnimationInterpolationMode mode) => mode switch
        {
            Schema.AnimationInterpolationMode.STEP => AnimationInterpolation.Step,
            Schema.AnimationInterpolationMode.CUBICSPLINE => AnimationInterpolation.CubicSpline,
            _ => AnimationInterpolation.Linear,
        };

        private static void Add(List<float> values, Vector3 value)
        {
            values.Add(value.X);
            values.Add(value.Y);
            values.Add(value.Z);
        }

        private static void Add(List<float> values, Quaternion value)
        {
            values.Add(value.X);
            values.Add(value.Y);
            values.Add(value.Z);
            values.Add(value.W);
        }

        private void EnsureVertices(int more)
        {
            if (vertexCount + more <= vertices.Length) return;
            Array.Resize(ref vertices, Math.Max(vertices.Length * 2, vertexCount + more));
        }

        private void EnsureIndices(int more)
        {
            if (indexCount + more <= indices.Length) return;
            Array.Resize(ref indices, Math.Max(indices.Length * 2, indexCount + more));
        }

        private void EnsureSkin(int more)
        {
            if (skinCount + more <= skinVertices.Length) return;
            Array.Resize(ref skinVertices, Math.Max(Math.Max(skinVertices.Length * 2, 256), skinCount + more));
        }

        private static Quaternion NormalizeOrIdentity(Quaternion value)
        {
            float length = value.Length();
            return length > 1e-12f ? Quaternion.Normalize(value) : Quaternion.Identity;
        }
    }
}
