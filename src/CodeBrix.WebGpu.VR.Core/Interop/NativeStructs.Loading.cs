using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

// The structs of ABI 1.4 (the loading display, a font's axes), byte for byte as
// hmd-native-tools/crates/codebrix-hmd/include/codebrix_hmd.h declares them (Rust: crates/codebrix-hmd/src/loading_api.rs).
// Sizes and offsets are pinned by the struct layout tests.

/// <summary>CbhmdLoadingOptions (input; 48 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NLoadingOptions
{
    public uint Size;
    public uint Flags;
    public float ColorR;
    public float ColorG;
    public float ColorB;
    public fixed byte TextColor[4];
    public float FadeIn;
    public float FadeOut;
    public byte* Text;
    public uint TextLen;
    public uint Pad;
}

/// <summary>CbhmdLoadingState (output; 72 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NLoadingState
{
    public uint Size;
    public uint Phase;
    public float Cover;
    public uint End;
    public double Seconds;
    public uint Models;
    public uint ModelsDone;
    public uint InstancesWaiting;
    public uint LodsWaiting;
    public uint WarmFrames;
    public uint WarmPipelines;
    public ulong MissedWhileUp;
    public uint Completed;
    public uint Pad;
    public double LastSeconds;
}

/// <summary>CbhmdFontAxis (output; 20 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NFontAxis
{
    public uint Tag;
    public float Min;
    public float Default;
    public float Max;
    public uint Flags;
}
