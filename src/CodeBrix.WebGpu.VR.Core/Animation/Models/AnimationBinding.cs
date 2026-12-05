using System;

namespace CodeBrix.WebGpu.VR.Animation.Models;

/// <summary>
/// One entry of a <see cref="DrawingAnimations"/> list: a keyframe track bound to a property (or a path travel,
/// a train, a formation). Returned by every <c>Bind</c> call so it can be removed again. In the VR contract a
/// binding is DATA - its track and what it drives cross with the drawing's description and are evaluated natively
/// every frame; bindings of callbacks (the source library's <c>Bind(Action&lt;double&gt;)</c> and the
/// <c>Func&lt;double, T&gt;</c> forms) do not exist, because they would need a call into C# every frame.
/// </summary>
public sealed class AnimationBinding
{
    private readonly Action<double> _apply;

    internal AnimationBinding(object target, AnimatedProperty? property, Action<double> apply)
        : this(target, property, apply, BindingMode.Replace)
    {
    }

    internal AnimationBinding(object target, AnimatedProperty? property, Action<double> apply, BindingMode mode)
    {
        Target = target;
        Property = property;
        _apply = apply;
        Mode = mode;
    }

    /// <summary>What the binding sets - an element, a layer, the camera, the track of a callback binding - or <c>null</c> for a plain time callback.</summary>
    public object Target { get; }

    /// <summary>The property it drives; or <c>null</c> for a formation.</summary>
    public AnimatedProperty? Property { get; }

    /// <summary>
    /// How the binding combines with other bindings of the same property:
    /// <see cref="BindingMode.Replace"/> (it sets the value) for every binding made without a
    /// mode, or <see cref="BindingMode.Add"/> / <see cref="BindingMode.Multiply"/>.
    /// </summary>
    public BindingMode Mode { get; }

    //The keyframe track the binding follows (KeyframeTrack<T>), or null; part of a drawing's description
    internal object Track { get; init; }

    //What else crosses for bindings that are not a track on a property: a PathTravelDescription, a PathTrain, a
    //  FormationElements, an SvgPartDescription; null otherwise
    internal object Description { get; init; }

    //For an Add or Multiply binding: the components of its target it combines into, restored to
    //  their resting values at the start of every DrawingAnimations.Apply
    internal object[] RestKeys { get; set; }

    /// <summary>Sets the bound value for a time (what <see cref="DrawingAnimations.Apply(double)"/> does for every binding): C# maths, the same evaluation the native side does every frame.</summary>
    /// <param name="seconds">The time.</param>
    public void Apply(double seconds) => _apply(seconds);
}
