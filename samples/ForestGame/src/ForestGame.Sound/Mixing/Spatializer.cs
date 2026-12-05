using System;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Sound.Dsp;

namespace ForestGame.Sound.Mixing;

/// <summary>
/// How much duller and quieter a source straight behind the listener is than the same source
/// in front.
/// </summary>
/// <param name="HighCutDb">Cut of the high frequencies directly behind, dB (a high shelf at 2 kHz).</param>
/// <param name="LevelDb">Level drop of the whole sound directly behind, dB.</param>
public readonly record struct RearCue(float HighCutDb, float LevelDb)
{
    /// <summary>The default: 8 dB high cut and 2 dB level drop straight behind.</summary>
    public static RearCue Default => new RearCue(8f, 2f);

    /// <summary>No rear cue.</summary>
    public static RearCue Off => new RearCue(0f, 0f);
}

/// <summary>
/// Binaural spatialisation for headphones with a parametric head model (no measured head-related
/// transfer functions), ported from the Rust game's audio engine operation for operation: air
/// absorption, four colouring filters (front, back, rear high cut, up), a pinna comb notch, the
/// interaural time difference (Woodworth) as one delay line read once per ear, Brown and Duda's
/// head-shadow filter per ear, the distance law per ear and the rear level cue; the reverberation
/// send is taken after the colouring. Parameters are recomputed every block (at most 32 samples)
/// from the source's position in head coordinates, approached with an 8 ms time constant, and
/// interpolated linearly per sample within the block.
/// </summary>
public sealed class Spatializer
{
    /// <summary>Head radius used by the model, metres.</summary>
    public const float HeadRadiusM = 0.0875f;
    /// <summary>Speed of sound used by the model, metres per second.</summary>
    public const float SpeedOfSound = 343f;
    /// <summary>Distance at which the distance gain is 1.</summary>
    public const float ReferenceDistanceM = 1f;
    /// <summary>Closest distance the distance law honours.</summary>
    public const float MinDistanceM = 0.5f;
    /// <summary>Distance where the roll-off changes from 6 to 3 dB per doubling.</summary>
    public const float KneeDistanceM = 12f;
    /// <summary>Sources further away than this are silent.</summary>
    public const float MaxDistanceM = 80f;
    /// <summary>Samples processed per parameter update.</summary>
    public const int SubBlock = 32;

    private const float BaseDelay = 20f;
    private const float SmoothS = 0.008f;
    private const float NotchDepth = 0.35f;

    private struct Params
    {
        public float GainL, GainR, DelayL, DelayR, AlphaL, AlphaR, AirHz, Front, Back, RearCutDb, Up, NotchDelay, Send;

        public static Params FromRelative(Vector3 rel, RearCue rear)
        {
            float d = MathF.Max(Glam.Length(rel), 0.05f);
            Vector3 u = Glam.Div(rel, d);
            float psi = MathF.Asin(Math.Clamp(u.X, -1f, 1f));
            float itd = WoodworthItd(psi) * DspMath.SR;
            var ear = new Vector3(HeadRadiusM, 0f, 0f);
            float dR = Glam.Length(rel - ear);
            float dL = Glam.Length(rel + ear);
            float thetaR = MathF.Acos(Math.Clamp(u.X, -1f, 1f));
            float thetaL = MathF.Acos(Math.Clamp(-u.X, -1f, 1f));
            float forward = -u.Z;
            float elev = MathF.Asin(Math.Clamp(u.Y, -1f, 1f));
            float notchHz = 7_600f + 2_400f * Math.Clamp(elev / (MathF.PI / 3f), -1f, 1f);
            float w = RearWeight(forward);
            float rearGain = DspMath.DbToGain(-rear.LevelDb * w);
            return new Params
            {
                GainL = DistanceGain(dL) * rearGain,
                GainR = DistanceGain(dR) * rearGain,
                DelayL = BaseDelay + itd * 0.5f,
                DelayR = BaseDelay - itd * 0.5f,
                AlphaL = ShadowAlpha(thetaL),
                AlphaR = ShadowAlpha(thetaR),
                AirHz = AirCutoffHz(d),
                Front = MathF.Max(forward, 0f),
                Back = MathF.Max(-forward, 0f),
                RearCutDb = rear.HighCutDb * w,
                Up = MathF.Max(u.Y, 0f),
                NotchDelay = DspMath.SR / (2f * notchHz),
                Send = MathF.Sqrt(DistanceGain(d)),
            };
        }

        public void Approach(in Params t, float k)
        {
            GainL += (t.GainL - GainL) * k;
            GainR += (t.GainR - GainR) * k;
            DelayL += (t.DelayL - DelayL) * k;
            DelayR += (t.DelayR - DelayR) * k;
            AlphaL += (t.AlphaL - AlphaL) * k;
            AlphaR += (t.AlphaR - AlphaR) * k;
            AirHz += (t.AirHz - AirHz) * k;
            Front += (t.Front - Front) * k;
            Back += (t.Back - Back) * k;
            RearCutDb += (t.RearCutDb - RearCutDb) * k;
            Up += (t.Up - Up) * k;
            NotchDelay += (t.NotchDelay - NotchDelay) * k;
            Send += (t.Send - Send) * k;
        }
    }

    private Params _cur;
    private bool _started;
    private OnePoleLp _air;
    private readonly Biquad[] _eq = new Biquad[4];
    private readonly Biquad.Coefficients[] _eqFrom = new Biquad.Coefficients[4];
    private readonly Biquad.Coefficients[] _eqTo = new Biquad.Coefficients[4];
    private readonly float[] _eqState = new float[4];
    private readonly DelayLine _pinna = new DelayLine(16);
    private readonly DelayLine _delay = new DelayLine(64);
    private FirstOrder _shadowL;
    private FirstOrder _shadowR;

    /// <summary>A processor with its delay lines allocated, ready for a source.</summary>
    public Spatializer()
    {
        Reset();
    }

    /// <summary>Woodworth's interaural time difference in seconds for a lateral angle (positive: source on the right).</summary>
    /// <param name="psi">Radians.</param>
    /// <returns>Seconds.</returns>
    public static float WoodworthItd(float psi) => HeadRadiusM / SpeedOfSound * (psi + MathF.Sin(psi));

    /// <summary>The distance gain (linear) at <paramref name="distance"/> metres from an ear.</summary>
    /// <param name="distance">Metres.</param>
    /// <returns>1/d to 12 m, then 3 dB per doubling, fading to 0 from 70 to 80 m.</returns>
    public static float DistanceGain(float distance)
    {
        float d = MathF.Max(distance, MinDistanceM);
        float g = d <= KneeDistanceM
            ? ReferenceDistanceM / d
            : ReferenceDistanceM / KneeDistanceM * MathF.Sqrt(KneeDistanceM / d);
        const float fadeStart = MaxDistanceM - 10f;
        return d > fadeStart ? g * Math.Clamp(1f - (d - fadeStart) / 10f, 0f, 1f) : g;
    }

    /// <summary>Brown and Duda's head-shadow parameter for the angle between the source direction and the ear's axis.</summary>
    /// <param name="theta">Radians.</param>
    /// <returns>2 facing the ear, 0.1 at 150 degrees.</returns>
    public static float ShadowAlpha(float theta)
    {
        const float alphaMin = 0.1f;
        const float thetaMin = 150f / 180f * MathF.PI;
        return (1f + alphaMin / 2f) + (1f - alphaMin / 2f) * MathF.Cos(theta / thetaMin * MathF.PI);
    }

    /// <summary>How strongly the rear cue applies: 0 in the front half, then b^1.5 with b = -forward.</summary>
    /// <param name="forward">The source direction's component along the facing direction.</param>
    /// <returns>0 to 1.</returns>
    public static float RearWeight(float forward)
    {
        float b = Math.Clamp(-forward, 0f, 1f);
        return b * MathF.Sqrt(b);
    }

    /// <summary>Corner frequency of the air-absorption low-pass at <paramref name="distance"/> metres.</summary>
    /// <param name="distance">Metres.</param>
    /// <returns>Hertz.</returns>
    public static float AirCutoffHz(float distance) => MathF.Max(20_000f * MathF.Exp(-MathF.Max(distance, 0f) / 35f), 2_500f);

    private static (float B0, float B1) ShadowCoefficients(float alpha)
    {
        const float w2 = 2f * SpeedOfSound / HeadRadiusM;
        const float k = 2f * DspMath.SR;
        float norm = 1f / (w2 + k);
        return ((w2 + alpha * k) * norm, (w2 - alpha * k) * norm);
    }

    private static float ShadowFeedback()
    {
        const float w2 = 2f * SpeedOfSound / HeadRadiusM;
        const float k = 2f * DspMath.SR;
        return (w2 - k) / (w2 + k);
    }

    private static void EqCoefficients(float front, float back, float rearCutDb, float up, Biquad.Coefficients[] into)
    {
        into[0] = Biquad.Design(BiquadKind.Peak, 2.5f * front, 3_500f, 1.2f);
        into[1] = Biquad.Design(BiquadKind.Peak, 2f * back, 1_100f, 1f);
        into[2] = Biquad.Design(BiquadKind.HighShelf, -rearCutDb, 2_000f, 0.7f);
        into[3] = Biquad.Design(BiquadKind.Peak, 4f * up, 7_500f, 1.5f);
    }

    /// <summary>Prepares the processor for a new source.</summary>
    public void Reset()
    {
        _cur = default;
        _started = false;
        _air = OnePoleLp.Create(20_000f);
        for (int k = 0; k < 4; k++)
        {
            _eq[k] = Biquad.Identity;
            _eqState[k] = float.NaN;
        }
        EqCoefficients(0f, 0f, 0f, 0f, _eqFrom);
        Array.Copy(_eqFrom, _eqTo, 4);
        _pinna.Clear();
        _delay.Clear();
        _shadowL = new FirstOrder { A1 = ShadowFeedback() };
        _shadowR = _shadowL;
    }

    /// <summary>
    /// Spatialises <paramref name="input"/> (at most <see cref="SubBlock"/> samples) for a source at
    /// <paramref name="rel"/> (head coordinates: +X right, +Y up, -Z forward) and adds it to the
    /// ears; adds the reverberation send to <paramref name="send"/>.
    /// </summary>
    /// <param name="input">The mono source signal.</param>
    /// <param name="rel">The source relative to the head, head coordinates.</param>
    /// <param name="rear">The rear cue.</param>
    /// <param name="outL">Left ear (added to).</param>
    /// <param name="outR">Right ear (added to).</param>
    /// <param name="send">Reverberation send (added to).</param>
    public void Process(ReadOnlySpan<float> input, Vector3 rel, RearCue rear, Span<float> outL, Span<float> outR, Span<float> send)
    {
        int n = input.Length;
        Params target = Params.FromRelative(rel, rear);
        Params prev = _cur;
        if (_started)
        {
            float k = 1f - MathF.Exp(-(float)n / (SmoothS * DspMath.SR));
            _cur.Approach(target, k);
        }
        else
        {
            _cur = target;
            _started = true;
        }
        Params p0 = prev.AirHz == 0f ? _cur : prev;
        Params p1 = _cur;

        float e0 = p1.Front, e1 = p1.Back, e2 = p1.RearCutDb / 8f, e3 = p1.Up;
        Array.Copy(_eqTo, _eqFrom, 4);
        if (Changed(e0, _eqState[0]) || Changed(e1, _eqState[1]) || Changed(e2, _eqState[2]) || Changed(e3, _eqState[3]))
        {
            EqCoefficients(e0, e1, p1.RearCutDb, e3, _eqTo);
            _eqState[0] = e0;
            _eqState[1] = e1;
            _eqState[2] = e2;
            _eqState[3] = e3;
        }
        bool eqMoving = !(_eqFrom[0] == _eqTo[0] && _eqFrom[1] == _eqTo[1] && _eqFrom[2] == _eqTo[2] && _eqFrom[3] == _eqTo[3]);
        float air0 = OnePoleLp.Coefficient(p0.AirHz), air1 = OnePoleLp.Coefficient(p1.AirHz);
        (float B0, float B1) sl0 = ShadowCoefficients(p0.AlphaL), sl1 = ShadowCoefficients(p1.AlphaL);
        (float B0, float B1) sr0 = ShadowCoefficients(p0.AlphaR), sr1 = ShadowCoefficients(p1.AlphaR);

        float invN = 1f / n;
        for (int i = 0; i < n; i++)
        {
            float t = (i + 1) * invN;
            _air.A = air0 + (air1 - air0) * t;
            float x = _air.Process(input[i]);
            for (int k = 0; k < 4; k++)
            {
                if (eqMoving || i == 0)
                {
                    _eq[k].SetCoefficients(Biquad.Coefficients.Lerp(_eqFrom[k], _eqTo[k], t));
                }
                x = _eq[k].Process(x);
            }
            _pinna.Push(x);
            float notched = (x + NotchDepth * _pinna.Read(p0.NotchDelay + (p1.NotchDelay - p0.NotchDelay) * t)) * (1f / (1f + NotchDepth));
            _delay.Push(notched);
            float l = _delay.Read(p0.DelayL + (p1.DelayL - p0.DelayL) * t);
            float r = _delay.Read(p0.DelayR + (p1.DelayR - p0.DelayR) * t);
            _shadowL.B0 = sl0.B0 + (sl1.B0 - sl0.B0) * t;
            _shadowL.B1 = sl0.B1 + (sl1.B1 - sl0.B1) * t;
            _shadowR.B0 = sr0.B0 + (sr1.B0 - sr0.B0) * t;
            _shadowR.B1 = sr0.B1 + (sr1.B1 - sr0.B1) * t;
            outL[i] += _shadowL.Process(l) * (p0.GainL + (p1.GainL - p0.GainL) * t);
            outR[i] += _shadowR.Process(r) * (p0.GainR + (p1.GainR - p0.GainR) * t);
            send[i] += x * (p0.Send + (p1.Send - p0.Send) * t);
        }
    }

    private static bool Changed(float a, float b) => MathF.Abs(a - b) >= 1e-4f || float.IsNaN(b);
}
