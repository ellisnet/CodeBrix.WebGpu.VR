using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

// The structs of the native library's C interface, byte for byte as
// hmd-native-tools/crates/codebrix-hmd/include/codebrix_hmd.h declares them (ABI 1.0). Sequential layout with C's
// natural alignment; every padding field the header writes out is written out here too. Booleans are bytes. The
// sizes and offsets are pinned by a test (Interop/NativeStructLayoutTests) against the header's numbers, which the
// header's own _Static_asserts and the Rust side's layout test pin as well.
//
// Structs that start with `Size` must have it set to their size (Marshal.SizeOf) before they are passed: the native
// side reads (or writes) only that many bytes, which is how a newer library accepts an older caller.

/// <summary>CbhmdVec2.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NVec2
{
    public float X;
    public float Y;
}

/// <summary>CbhmdVec3.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NVec3
{
    public float X;
    public float Y;
    public float Z;
}

/// <summary>CbhmdVec4 (also quaternions: x, y, z, w).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NVec4
{
    public float X;
    public float Y;
    public float Z;
    public float W;
}

/// <summary>CbhmdPose: a unit quaternion and a position (28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NPose
{
    public NVec4 Orientation;
    public NVec3 Position;
}

/// <summary>CbhmdPixelRect.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NPixelRect
{
    public uint X;
    public uint Y;
    public uint Width;
    public uint Height;
}

/// <summary>CbhmdSessionOptions (input; 144 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NSessionOptions
{
    public uint Size;
    public uint RenderScaleMode;
    public float RenderScale;
    public float DynMin;
    public float DynMax;
    public float DynStart;
    public float DynTargetMs;
    public byte Reproject;
    public byte RecentreOnPutOn;
    public byte PositionTracking;
    public byte Controllers;
    public byte ControllerPositionsNotRead;
    public byte TapHeadingFromCameras;
    public byte GhostControllersNotRead;
    public byte HoldToStraighten;
    public byte StraightenOnReturn;
    public byte Multiview;
    public byte Msaa;
    public byte MaxAnisotropy;
    public uint Distortion;
    public float LateLatchMs;
    public uint EyeSeparationMode;
    public float EyeSeparationMm;
    public float CalibratedEyeHeight;
    public uint DisplayWidth;
    public uint DisplayHeight;
    public float DisplayHz;
    public ulong QueueBytes;
    public byte* OutputFolder;
    public uint OutputFolderLen;
    public uint Pad1;
    public byte* RecordName;
    public uint RecordNameLen;
    public float RecordMinutes;
    public uint RecordRoomEvery;
    public uint Pad2;
    public NLoadingOptions* LoadingAtStart;
    public ulong InterfaceFont;
    public uint ControllerUse;
    public uint Pad3;
}

/// <summary>CbhmdHeadlessOptions (input; 40 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NHeadlessOptions
{
    public uint Size;
    public byte Gpu;
    public byte GpuTiming;
    public byte Pad0;
    public byte Pad1;
    public uint EyeWidth;
    public uint EyeHeight;
    public float RenderScale;
    public float FrameRate;
    public uint Optics;
    public uint Pad2;
    public NSessionOptions* Base;
}

/// <summary>CbhmdSessionInfo (output; 288 bytes; names NUL-padded UTF-8).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NSessionInfo
{
    public uint Size;
    public fixed byte HeadsetName[64];
    public fixed byte ProfileName[64];
    public fixed byte GpuName[128];
    public uint DisplayWidth;
    public uint DisplayHeight;
    public float DisplayHz;
    public uint EyeTextureWidth;
    public uint EyeTextureHeight;
    public byte Multiview;
    public byte Headless;
    public byte Pad0;
    public byte Pad1;
    public uint AbiVersion;
}

/// <summary>CbhmdRuntimeSettings (input and output; 52 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NRuntimeSettings
{
    public uint Size;
    public uint EyeSeparationMode;
    public float EyeSeparationMm;
    public uint RenderScaleMode;
    public float RenderScale;
    public float DynMin;
    public float DynMax;
    public float DynStart;
    public float DynTargetMs;
    public float LateLatchMs;
    public uint Distortion;
    public byte Reproject;
    public byte RecentreOnPutOn;
    public byte HoldToStraighten;
    public byte StraightenOnReturn;
    public byte Multiview;
    public byte Pad0;
    public ushort Pad1;
}

/// <summary>CbhmdHand (part of the frame; 100 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NHand
{
    public uint Status;
    public uint Flags;
    public NPose PoseRoom;
    public NPose PoseWorld;
    public float Trigger;
    public float Grip;
    public NVec2 Thumbstick;
    public NVec2 Trackpad;
    public uint Buttons;
    public float MenuHoldProgress;
    public int BatteryPercent;
}

/// <summary>CbhmdFrame (output; 360 bytes, 352 before ABI 1.8).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NFrame
{
    public uint Size;
    public uint Flags;
    public ulong Frame;
    public double Time;
    public float Dt;
    public float RenderScale;
    public NPose HeadRoom;
    public NPose HeadWorld;
    public NHand Left;
    public NHand Right;
    public float LensSeparationMm;
    public float EyeSeparationMm;
    public float PlayspaceYaw;
    public NVec3 PlayspaceOffset;
    public float EyeHeight;
    public NVec3 LocoMoved;
    public float LocoTurned;
    public float LocoSpeedFraction;
    public int MenuHighlighted;
    public uint EventsPending;
    public uint RenderWidth;
    public uint RenderHeight;
    public float Altitude;
    public uint Pad;
}

/// <summary>CbhmdEvent (output; 312 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NEvent
{
    public uint Kind;
    public int Hand;
    public ulong Handle;
    public ulong Frame;
    public double Time;
    public int I0;
    public int I1;
    public float F0;
    public float F1;
    public uint TextLen;
    public fixed byte Text[256];
    public uint Pad;
}

/// <summary>CbhmdStatistics (output; 272 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NStatistics
{
    public uint Size;
    public uint Pad;
    public ulong Frames;
    public ulong MissedFrames;
    public float GpuMsLast;
    public float GpuMsMean;
    public float GpuMsMax;
    public float RenderScale;
    public float RenderScaleLowest;
    public float CpuApplyMs;
    public float CpuUpdateMs;
    public float CpuRecordMs;
    public fixed float PassMs[8];
    public uint CommandsApplied;
    public uint BatchesWaiting;
    public ulong QueueBytesUsed;
    public ulong UploadBytesLastSecond;
    public uint ModelsInstances;
    public uint ModelsDrawn;
    public uint ModelsCulled;
    public uint ModelsTooFar;
    public uint ModelsLodNear;
    public uint ModelsLodFar;
    public uint ModelsAnimated;
    public uint ModelsDrawCallsPerEye;
    public ulong ModelsTrianglesPerEye;
    public float ModelsCpuPrepareMs;
    public float ModelsCpuRecordMs;
    public uint PanelsCount;
    public uint Pad2;
    public ulong PanelsTextureBytes;
    public uint DrawingsRendered;
    public float DrawingsGpuMs;
    public uint WaterCaptures;
    public uint WaterSurfaces;
    public ulong WaterVertices;
    public uint WaterCaptureWidth;
    public uint WaterCaptureHeight;
    public uint WaterLocalLights;
    public uint Pad3;
    public uint DrawingsCount;
    public uint DrawingsAttached;
    public float DrawingsCpuMs;
    public uint Pad4;
    public ulong DrawingsRedrawsTotal;
    public ulong DrawingsTextureBytes;
    public ulong MissedFramesLoading;
    public uint LoadingPhase;
    public uint PassFlags;
    public ulong PassFrame;
}

/// <summary>CbhmdLocomotion (input; 36 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NLocomotion
{
    public uint Size;
    public byte Enabled;
    public byte Vignette;
    public byte MoveHand;
    public byte TurnHand;
    public float Speed;
    public float SnapAngle;
    public float SnapDeadTime;
    public float SnapRepeat;
    public float Deadzone;
    public float SnapThreshold;
    public float SnapRearm;
}

/// <summary>CbhmdWalkArea (input; 40 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NWalkArea
{
    public uint Size;
    public uint BoundsKind;
    public float BoundsSize;
    public float BodyRadius;
    public uint ColliderCount;
    public uint GridColumns;
    public uint GridRows;
    public float GridOriginX;
    public float GridOriginZ;
    public float GridCell;
}

/// <summary>CbhmdActivation (input; 8 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NActivation
{
    public uint Size;
    public byte ShowControllers;
    public byte ShowGhosts;
    public byte ShowPrompts;
    public byte ShowPointerRays;
}

/// <summary>CbhmdMenuEntry (12 bytes; an array element).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NMenuEntry
{
    public int Id;
    public uint LabelOffset;
    public uint LabelLen;
}

/// <summary>CbhmdPanelPlacement (input; 56 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NPanelPlacement
{
    public uint Size;
    public uint Anchor;
    public NPose Pose;
    public NVec2 Extent;
    public uint Layer;
    public float FollowSlack;
    public float FollowTurnRate;
}

/// <summary>CbhmdScriptedHand (part of the scripted frame; 168 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NScriptedHand
{
    public uint Status;
    public uint Flags;
    public NPose PoseRoom;
    public float Trigger;
    public float Grip;
    public NVec2 Thumbstick;
    public NVec2 Trackpad;
    public uint Buttons;
    public NPose GhostPose;
    public float GhostFade;
    public uint BatteryPercent;
    public uint RefuseTapLen;
    public fixed byte RefuseTap[64];
}

/// <summary>CbhmdScriptedFrame (input; 392 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NScriptedFrame
{
    public uint Size;
    public uint Flags;
    public NPose HeadRoom;
    public int Volume;
    public float TeleportX;
    public float TeleportZ;
    public float TeleportHeading;
    public uint Pad;
    public NScriptedHand Left;
    public NScriptedHand Right;
}
