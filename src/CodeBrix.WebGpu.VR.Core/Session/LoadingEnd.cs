namespace CodeBrix.WebGpu.VR;

/// <summary>Which end of the loading display was asked for (<see cref="LoadingState.EndRequested"/>).</summary>
public enum LoadingEnd
{
    /// <summary>None yet.</summary>
    None = 0,

    /// <summary>Once everything asked for before is ready (<see cref="SessionLoading.EndWhenReady"/>).</summary>
    WhenReady = 1,

    /// <summary>At once (<see cref="SessionLoading.End"/>).</summary>
    Now = 2,
}
