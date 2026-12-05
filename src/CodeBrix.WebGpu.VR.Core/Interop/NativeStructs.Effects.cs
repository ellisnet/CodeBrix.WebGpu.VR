using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

// The structs of the native library's ABI 1.2 functions: published level-of-detail states, local lights, shadows,
// environments, glows, particles, water, sprite lists and ray hits, byte for byte as include/codebrix_hmd.h declares
// them. The same rules as NativeStructs.cs; the sizes and offsets are pinned by NativeEffectsStructLayoutTests.

/// <summary>CbhmdLodState (16 bytes; kind 0 not drawn, 1 culled, 2 beyond the cut-off, 3 one level whole, 4 fading).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NLodState
{
    public uint Kind;
    public int Level;
    public int NextLevel;
    public float Progress;
}

/// <summary>CbhmdLocalLight (60 bytes; kind 0 point, 1 spot).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NLocalLight
{
    public uint Kind;
    public NVec3 Position;
    public NVec3 Direction;
    public NVec3 Color;
    public float Intensity;
    public float Range;
    public float InnerAngle;
    public float OuterAngle;
    public byte CastsShadows;
    public byte Pad0;
    public ushort Pad1;
}

/// <summary>CbhmdSunShadows (60 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NSunShadows
{
    public uint Size;
    public byte Enabled;
    public byte Pad0;
    public ushort Pad1;
    public uint MapSize;
    public uint Cascades;
    public NVec3 RegionMin;
    public NVec3 RegionMax;
    public uint Softness;
    public float Strength;
    public float CascadeReach;
    public float SplitWeight;
    public float CascadeBlend;
}

/// <summary>CbhmdSpotShadows (16 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NSpotShadows
{
    public uint Size;
    public uint MapSize;
    public uint Softness;
    public float Strength;
}

/// <summary>CbhmdEnvironmentOptions (32 bytes; 0 = the default).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NEnvironmentOptions
{
    public uint Size;
    public uint CubeSize;
    public uint IrradianceSize;
    public uint IrradianceSourceSize;
    public uint PrefilteredSize;
    public uint PrefilteredMipLevels;
    public uint SpecularSampleCount;
    public uint MaxSourceWidth;
}

/// <summary>CbhmdProceduralSky (96 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NProceduralSky
{
    public uint Size;
    public NVec3 SunDirection;
    public NVec3 SunColor;
    public float SunIntensity;
    public float SunAngularRadius;
    public float SunGlow;
    public NVec3 Zenith;
    public NVec3 Horizon;
    public NVec3 Ground;
    public float Turbidity;
    public float Intensity;
    public NVec3 Up;
}

/// <summary>CbhmdEnvironmentInfo (24 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NEnvironmentInfo
{
    public uint Size;
    public uint CubeSize;
    public uint IrradianceSize;
    public uint PrefilteredSize;
    public uint PrefilteredMipLevels;
    public byte Procedural;
    public byte Pad0;
    public ushort Pad1;
}

/// <summary>CbhmdGlow (72 bytes; facing 0 each eye, 1 fixed along right and up).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NGlow
{
    public NVec3 Position;
    public float Size;
    public NVec3 Color;
    public float Intensity;
    public byte HasPulse;
    public byte Facing;
    public ushort Pad;
    public float PulseRate;
    public float PulseDepth;
    public float PulsePhase;
    public NVec3 Right;
    public NVec3 Up;
}

/// <summary>CbhmdParticleOptions (20 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParticleOptions
{
    public uint Size;
    public uint Capacity;
    public uint Seed;
    public uint Blend;
    public float MaxStep;
}

/// <summary>CbhmdParticleSettings (88 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParticleSettings
{
    public uint Size;
    public NVec3 Acceleration;
    public float Drag;
    public float SizeBirth;
    public float SizeDeath;
    public NVec3 ColorBirth;
    public NVec3 ColorDeath;
    public float OpacityBirth;
    public float OpacityDeath;
    public float Intensity;
    public float FadeOut;
    public float StretchFactor;
    public float StretchMax;
    public byte HasStretch;
    public byte Lit;
    public byte Visible;
    public byte Pad;
    public ulong Texture;
}

/// <summary>CbhmdParticleEmitter (72 bytes; shape 0 point, 1 sphere, 2 box, 3 cone).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParticleEmitter
{
    public uint Shape;
    public float Radius;
    public NVec3 HalfExtents;
    public float Angle;
    public NVec3 Position;
    public NVec3 Direction;
    public float Spread;
    public float Rate;
    public float SpeedMin;
    public float SpeedMax;
    public float LifeMin;
    public float LifeMax;
}

/// <summary>CbhmdEffectState (32 bytes): a particle system's or a wave field's published state.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NEffectState
{
    public double SimulatedTime;
    public ulong StepsTaken;
    public uint Spawned;
    public uint AliveAtMost;
    public uint LastStepCount;
    public uint Pad;
}

/// <summary>CbhmdWaveFieldOptions (44 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NWaveFieldOptions
{
    public uint Size;
    public uint Columns;
    public uint Rows;
    public NVec2 Extent;
    public float WaveSpeed;
    public float Damping;
    public uint EdgeKind;
    public uint EdgeWidth;
    public float StepsPerSecond;
    public uint MaxStepsPerFrame;
}

/// <summary>CbhmdWaveDisturb (88 bytes; op 0 drop, 1 wake set, 2 wake clear, 3 rain set, 4 rain clear, 5 stir press, 6 stir move, 7 stir release).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NWaveDisturb
{
    public uint Size;
    public uint Op;
    public uint SlotOrPointer;
    public byte HasPoint;
    public byte HasArea;
    public ushort Pad;
    public NVec2 Position;
    public float Radius;
    public float Depth;
    public float Strength;
    public float Bob;
    public float BobRate;
    public float WakeRadius;
    public float RainRate;
    public float RadiusMin;
    public float RadiusMax;
    public float DepthMin;
    public float DepthMax;
    public NVec2 AreaMin;
    public NVec2 AreaMax;
    public uint Seed;
}

/// <summary>CbhmdGerstner (24 bytes; speed NaN: deep water).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NGerstner
{
    public float Direction;
    public float Wavelength;
    public float Amplitude;
    public float Steepness;
    public float Phase;
    public float Speed;
}

/// <summary>CbhmdWaterSurface (192 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NWaterSurface
{
    public uint Size;
    public NVec3 Center;
    public NVec2 Extent;
    public float Rotation;
    public uint Grid;
    public ulong Field;
    public NVec2 FieldExtent;
    public float HeightScale;
    public byte Displace;
    public byte HasWaves;
    public byte ScreenReflections;
    public byte LocalLightHighlights;
    public float Gravity;
    public float DetailStrength;
    public float DetailWavelength;
    public float DetailSpeed;
    public uint DetailSeed;
    public NVec3 Absorption;
    public NVec3 ScatteringColor;
    public float Turbidity;
    public float Refraction;
    public float Reflectivity;
    public float Roughness;
    public float SunGlint;
    public byte HasCaustics;
    public byte ReceivesShadows;
    public ushort Pad0;
    public float CausticsStrength;
    public float CausticsScale;
    public float CausticsSpeed;
    public float CausticsFocus;
    public float CausticsDepthFade;
    public float SoftShore;
    public float SheenStrength;
    public float SheenScale;
    public float SheenDrift;
    public float SheenSlopeGain;
    public float SheenHeightGain;
    public ulong Mask;
    public float MaskThreshold;
    public NVec2 Flow;
    public uint Pad2;
}

/// <summary>CbhmdSprite (152 bytes): one record of a panel's sprite list.</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NSprite
{
    public uint Kind;
    public uint Pad0;
    public ulong Texture;
    public fixed float Dest[4];
    public fixed float Source[4];
    public fixed float Points[8];
    public fixed float Color[4];
    public float Thickness;
    public uint Segments;
    public NMat3x2 Transform;
    public ulong Font;
    public float TextSize;
    public uint TextOffset;
    public uint TextLen;
    public uint Pad1;
}

/// <summary>CbhmdRayHit (40 bytes; kind 0 none, 1 panel, 2 instance).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NRayHit
{
    public uint Kind;
    public uint Pad;
    public ulong Handle;
    public NVec2 Pixel;
    public NVec3 Point;
    public float Distance;
}
