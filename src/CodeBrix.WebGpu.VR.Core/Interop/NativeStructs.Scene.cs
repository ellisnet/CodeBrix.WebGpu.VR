using System.Numerics;
using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

// The structs of the native library's scene functions (ABI 1.1): textures, meshes, materials, models, instances,
// levels of detail, animation and the scene's look, byte for byte as include/codebrix_hmd.h declares them. The same
// rules as NativeStructs.cs; the sizes and offsets are pinned by NativeSceneStructLayoutTests.

/// <summary>CbhmdMat4: 16 floats in System.Numerics memory order (M11, M12, ..., M44).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NMat4
{
    public fixed float M[16];

    public static NMat4 From(Matrix4x4 m)
    {
        NMat4 n = default;
        n.M[0] = m.M11; n.M[1] = m.M12; n.M[2] = m.M13; n.M[3] = m.M14;
        n.M[4] = m.M21; n.M[5] = m.M22; n.M[6] = m.M23; n.M[7] = m.M24;
        n.M[8] = m.M31; n.M[9] = m.M32; n.M[10] = m.M33; n.M[11] = m.M34;
        n.M[12] = m.M41; n.M[13] = m.M42; n.M[14] = m.M43; n.M[15] = m.M44;
        return n;
    }

    public Matrix4x4 ToMatrix() => new Matrix4x4(M[0], M[1], M[2], M[3], M[4], M[5], M[6], M[7], M[8], M[9], M[10], M[11], M[12], M[13], M[14], M[15]);
}

/// <summary>CbhmdMat3x2: System.Numerics Matrix3x2 order (M11, M12, M21, M22, M31, M32).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NMat3x2
{
    public fixed float M[6];

    public static NMat3x2 From(Matrix3x2 m)
    {
        NMat3x2 n = default;
        n.M[0] = m.M11; n.M[1] = m.M12; n.M[2] = m.M21; n.M[3] = m.M22; n.M[4] = m.M31; n.M[5] = m.M32;
        return n;
    }
}

/// <summary>CbhmdNodeTransform (40 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NNodeTransform
{
    public NVec3 Translation;
    public NVec4 Rotation;
    public NVec3 Scale;
}

/// <summary>CbhmdSampler (24 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NSampler
{
    public uint AddressU;
    public uint AddressV;
    public uint MagFilter;
    public uint MinFilter;
    public uint MipmapFilter;
    public float MaxAnisotropy;
}

/// <summary>CbhmdImageDesc (28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NImageDesc
{
    public uint Size;
    public uint Width;
    public uint Height;
    public uint Stride;
    public uint Format;
    public uint ColorSpace;
    public byte Mipmaps;
    public byte Premultiply;
    public ushort Pad;
}

/// <summary>CbhmdModelOptions (24 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NModelOptions
{
    public uint Size;
    public uint UploadPauseMs;
    public ulong UploadBytesPerStep;
    public uint MaxAnisotropy;
    public uint Pad;
}

/// <summary>CbhmdInstanceLook (32 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NInstanceLook
{
    public NVec3 Tint;
    public float Alpha;
    public float EmissiveStrength;
    public NVec3 Highlight;
}

/// <summary>CbhmdAnimCommand (52 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NAnimCommand
{
    public uint Size;
    public uint Op;
    public uint StateId;
    public int Clip;
    public uint LoopMode;
    public float Speed;
    public float StartTime;
    public int Layer;
    public float FadeDuration;
    public float Weight;
    public uint SetMask;
    public float Time;
    public byte Paused;
    public byte StopWhenZero;
    public ushort Pad;
}

/// <summary>CbhmdAnimState (36 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NAnimState
{
    public uint StateId;
    public int Clip;
    public int Layer;
    public uint Flags;
    public float Time;
    public float NormalizedTime;
    public float Weight;
    public float Speed;
    public uint LoopCount;
}

/// <summary>CbhmdLitMaterial (104 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NLitMaterial
{
    public uint Size;
    public uint Pad0;
    public ulong BaseColorTexture;
    public NVec4 BaseColor;
    public NSampler Sampler;
    public float Shininess;
    public float SpecularStrength;
    public float AlphaCutoff;
    public uint AlphaMode;
    public NMat3x2 TextureTransform;
    public byte Unlit;
    public byte DoubleSided;
    public byte HasSampler;
    public byte Pad1;
    public uint Pad2;
}

/// <summary>CbhmdDirectionalLight (28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NDirectionalLight
{
    public NVec3 Direction;
    public NVec3 Color;
    public float Intensity;
}

/// <summary>CbhmdLighting (336 bytes; 296 before ABI 1.2).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NLighting
{
    public uint Size;
    public NVec3 LightDirection;
    public NVec4 LightColor;
    public float LightIntensity;
    public NVec3 AmbientColor;
    public NVec3 AmbientGroundColor;
    public float Exposure;
    public byte HasGroundColor;
    public byte Pad0;
    public ushort Pad1;
    public uint AdditionalCount;
    public fixed byte Additional[8 * 28];
    public uint AmbientMode;
    public float EnvironmentIntensity;
    public ulong Environment;
    public float EnvironmentRotation;
    public uint Pad2;
    public NVec3 AmbientUp;
    public uint Pad3;
}

/// <summary>CbhmdSky (56 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NSky
{
    public uint Size;
    public uint Mode;
    public NVec3 Zenith;
    public float Blur;
    public float Intensity;
    public float Rotation;
    public ulong Environment;
    public NVec3 Horizon;
    public byte HasHorizon;
    public byte SunDisc;
    public ushort Pad;
}

/// <summary>CbhmdFog (28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NFog
{
    public byte Enabled;
    public byte Pad0;
    public ushort Pad1;
    public NVec3 Color;
    public float Start;
    public float End;
    public float MaxAmount;
}

/// <summary>CbhmdGroundMaterial (40 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NGroundMaterial
{
    public ulong BaseColor;
    public ulong Normal;
    public ulong Arm;
    public NVec3 Tint;
    public float TileSize;
}

/// <summary>CbhmdGround (112 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NGround
{
    public uint Size;
    public float PatchSize;
    public NVec2 Center;
    public float Side;
    public float Height;
    public NGroundMaterial Primary;
    public NGroundMaterial Secondary;
    public byte HasSecondary;
    public byte Pad0;
    public ushort Pad1;
    public uint Pad2;
}

/// <summary>CbhmdQuality (24 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NQuality
{
    public uint Size;
    public float DrawDistance;
    public float AnimationDistance;
    public float LodDistanceScale;
    public byte NormalMaps;
    public byte Specular;
    public byte DepthPrepass;
    public byte FrustumCulling;
    public byte TwoPassDoubleSided;
    public byte SortBlendedByCurrentPose;
    public byte HiddenAreaMask;
    public byte Pad;
}
