namespace CodeBrix.WebGpu.VR.Animation.Water;

//The water at one point: height, slope and Laplacian (where light focuses), calibrated units
internal struct RippleSample
{
    internal float Height;
    internal float SlopeX;
    internal float SlopeY;
    internal float Focus;
}
