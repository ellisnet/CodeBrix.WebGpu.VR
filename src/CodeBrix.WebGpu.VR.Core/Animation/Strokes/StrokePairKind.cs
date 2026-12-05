namespace CodeBrix.WebGpu.VR.Animation.Strokes;

//What a slot does over a stroke-level transition
internal enum StrokePairKind
{
    //A stroke of each set: it slides, turns, resizes and recolours
    Paired = 0,

    //Only in the first set: it paints itself off
    Leaves = 1,

    //Only in the second set: it paints itself on
    Arrives = 2,
}
