using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

//An affine map in double precision, in the row-vector convention of Matrix3x2 (p' = p * M):
//  x' = x * M11 + y * M21 + M31, y' = x * M12 + y * M22 + M32. The (native) hard-edged rasterizer maps
//  geometry with it; an ownership map takes pixel centres back into an element's own units with it.
internal readonly struct HardEdgeMatrix
{
    internal readonly double M11, M12, M21, M22, M31, M32;

    internal HardEdgeMatrix(double m11, double m12, double m21, double m22, double m31, double m32)
    {
        M11 = m11;
        M12 = m12;
        M21 = m21;
        M22 = m22;
        M31 = m31;
        M32 = m32;
    }

    internal static HardEdgeMatrix Identity => new HardEdgeMatrix(1, 0, 0, 1, 0, 0);

    internal static HardEdgeMatrix From(Matrix3x2 m) => new HardEdgeMatrix(m.M11, m.M12, m.M21, m.M22, m.M31, m.M32);

    //This map first, then next
    internal HardEdgeMatrix Then(HardEdgeMatrix next) => new HardEdgeMatrix(
        (M11 * next.M11) + (M12 * next.M21),
        (M11 * next.M12) + (M12 * next.M22),
        (M21 * next.M11) + (M22 * next.M21),
        (M21 * next.M12) + (M22 * next.M22),
        (M31 * next.M11) + (M32 * next.M21) + next.M31,
        (M31 * next.M12) + (M32 * next.M22) + next.M32);

    internal double Determinant => (M11 * M22) - (M12 * M21);

    //The largest factor by which the map stretches any direction (the larger singular value)
    internal double MaxStretch
    {
        get
        {
            double s = (M11 * M11) + (M12 * M12) + (M21 * M21) + (M22 * M22);
            double det = Determinant;
            double root = Math.Sqrt(Math.Max(0.0, (s * s) - (4.0 * det * det)));
            return Math.Sqrt((s + root) / 2.0);
        }
    }

    internal bool TryInvert(out HardEdgeMatrix inverse)
    {
        double det = Determinant;
        if (det == 0 || !double.IsFinite(det))
        {
            inverse = Identity;
            return false;
        }
        double i11 = M22 / det, i12 = -M12 / det, i21 = -M21 / det, i22 = M11 / det;
        inverse = new HardEdgeMatrix(i11, i12, i21, i22,
            -((M31 * i11) + (M32 * i21)), -((M31 * i12) + (M32 * i22)));
        return true;
    }

    internal void Transform(double x, double y, out double tx, out double ty)
    {
        tx = (x * M11) + (y * M21) + M31;
        ty = (x * M12) + (y * M22) + M32;
    }
}
