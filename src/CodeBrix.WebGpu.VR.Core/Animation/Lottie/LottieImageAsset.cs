using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>
/// An image a Lottie document refers to: what its image layers draw. Its pixels are the
/// application's (<see cref="DrawingLottieShape.SetImage"/>), except an image embedded in the
/// document as a <c>data:</c> URL, which is decoded when the document is read.
/// </summary>
public sealed class LottieImageAsset : IEquatable<LottieImageAsset>
{
    /// <summary>Creates an image asset description.</summary>
    /// <param name="id">The asset's id (what image layers name in "refId").</param>
    /// <param name="size">The authored width and height, when the asset gives them.</param>
    /// <param name="location">The asset's location: its directory ("u") and file name ("p"), or the <c>data:</c> URL as written.</param>
    /// <param name="isDataUrl">Whether the location is a <c>data:</c> URL (the encoded bytes are inside the document).</param>
    public LottieImageAsset(string id, SizeF? size, string location, bool isDataUrl)
    {
        Id = id ?? string.Empty;
        Size = size;
        Location = location ?? string.Empty;
        IsDataUrl = isDataUrl;
    }

    /// <summary>The asset's id.</summary>
    public string Id { get; }

    /// <summary>The authored width and height, when the asset gives them; the picture is fitted into that box.</summary>
    public SizeF? Size { get; }

    /// <summary>The asset's location: directory plus file name, or the <c>data:</c> URL.</summary>
    public string Location { get; }

    /// <summary>Whether <see cref="Location"/> is a <c>data:</c> URL.</summary>
    public bool IsDataUrl { get; }

    /// <summary>Whether another asset description is equal.</summary>
    /// <param name="other">The other description.</param>
    /// <returns><c>true</c> when they are equal.</returns>
    public bool Equals(LottieImageAsset other) => other != null && Id == other.Id && Nullable.Equals(Size, other.Size)
        && Location == other.Location && IsDataUrl == other.IsDataUrl;

    /// <inheritdoc />
    public override bool Equals(object obj) => Equals(obj as LottieImageAsset);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Id, Size, Location, IsDataUrl);
}
