using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Graphics.Cbmd;

/// <summary>A glTF animation clip of a <see cref="ModelData" />: a name and its channels.</summary>
internal sealed class ModelAnimationData
{
    /// <summary>The name, or null.</summary>
    public string Name { get; set; }

    /// <summary>The channels (node-property channels).</summary>
    public List<ModelAnimationChannelData> Channels { get; set; } = new List<ModelAnimationChannelData>();
}
