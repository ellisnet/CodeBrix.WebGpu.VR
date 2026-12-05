using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The session's play space (<see cref="VrSession.PlaySpace"/>): where the tracked room sits in the world.
/// </summary>
/// <remarks>
/// <see cref="Current"/> is read from the newest frame; every other member is a command applied before a frame's
/// update (with native locomotion moving the play space as well, the newest frame always says where it is).
/// </remarks>
public sealed class SessionPlaySpace
{
    private readonly VrSession session;
    private float calibratedEyeHeight;
    private volatile float altitude;

    internal SessionPlaySpace(VrSession session, float calibratedEyeHeight)
    {
        this.session = session;
        this.calibratedEyeHeight = calibratedEyeHeight;
    }

    /// <summary>
    /// The play space of the newest frame (before the first frame: the room at the origin at the calibrated eye
    /// height, at the altitude set).
    /// </summary>
    public PlaySpace Current
    {
        get
        {
            FrameInput latest = session.LatestFrame;
            return latest != null ? latest.PlaySpace : new PlaySpace(0f, new Vector3(0f, calibratedEyeHeight, 0f), altitude);
        }
    }

    /// <summary>
    /// The eye height (metres above the world floor, 0.5 to 2.5) the floor is calibrated to at every recentre:
    /// setting it is a command that takes effect at the next recentre.
    /// </summary>
    public float CalibratedEyeHeight
    {
        get => calibratedEyeHeight;
        set
        {
            NativeCall.Check(NativeMethods.cbhmd_eye_height_set(session.Native, value), "Setting the calibrated eye height");
            calibratedEyeHeight = value;
        }
    }

    /// <summary>
    /// The play space's ALTITUDE: how far its floor is above the world floor (y = 0), metres - 0 on the ground,
    /// positive in the air, negative below the world floor; -10 000 to 10 000. Setting it is a command that changes
    /// ONLY the height: native walking in the same frame (which moves only X and Z) is never undone, and a
    /// recentre, <see cref="PlaceHead"/> and <see cref="Set"/> of a play space with the same altitude keep it.
    /// </summary>
    /// <remarks>
    /// <para>
    /// The head, the controllers, their ghosts, the library's activation plate, the menu, the loading display's
    /// line, head-anchored panels and panels that follow the gaze all move with it (they are placed relative to
    /// the wearer); world-anchored panels and the scene stay where they are. Walking, the walk area, the comfort
    /// vignette and the fog are not changed by it.
    /// </para>
    /// <para>
    /// It is applied AT ONCE in the frame the command reaches: to rise or sink smoothly, set it every update
    /// (with a speed eased in and out). Reading it returns the value the application set last (only the
    /// application changes it); the frame says what was drawn (<see cref="FrameInput.PlaySpace"/>, its
    /// <see cref="PlaySpace.Altitude"/>). A value outside the range or not finite throws <see cref="VrException"/>
    /// (<see cref="VrStatus.InvalidArgument"/>).
    /// </para>
    /// </remarks>
    public float Altitude
    {
        get => altitude;
        set
        {
            NativeCall.Check(NativeMethods.cbhmd_playspace_altitude_set(session.Native, value), "Setting the play space's altitude");
            altitude = value;
        }
    }

    /// <summary>
    /// Sets room to world: its turn, its translation and its altitude (<see cref="PlaySpace.Altitude"/>), in one
    /// frame (commands; the altitude only when it differs from <see cref="Altitude"/>).
    /// </summary>
    /// <param name="space">The play space.</param>
    public void Set(PlaySpace space)
    {
        using (session.Batch())
        {
            NativeCall.Check(NativeMethods.cbhmd_playspace_set(session.Native, space.Yaw, Interop.Native.FromVector3(space.Offset)), "Setting the play space");
            if (!space.Altitude.Equals(altitude))
            {
                Altitude = space.Altitude;
            }
        }
    }

    /// <summary>
    /// Puts the head (as of the frame the command is applied in) above the world point (its X and Z; the height and
    /// the <see cref="Altitude"/> are kept), facing <paramref name="heading"/> (radians, positive left, 0 = -Z): a
    /// teleport.
    /// </summary>
    /// <param name="worldXz">The world point (Y ignored).</param>
    /// <param name="heading">The world heading.</param>
    public void PlaceHead(Vector3 worldXz, float heading)
        => NativeCall.Check(NativeMethods.cbhmd_playspace_place_head(session.Native, worldXz.X, worldXz.Z, heading), "Placing the head");

    /// <summary>
    /// Recentres before the next frame: straight ahead is where the head looks, its position the room origin; the
    /// world stays where it was, the eye height above the play space's floor is re-calibrated and the
    /// <see cref="Altitude"/> is KEPT - a recentre in the air does not drop the wearer
    /// (<see cref="VrEventKind.Recentred"/>).
    /// </summary>
    public void Recentre() => NativeCall.Check(NativeMethods.cbhmd_recentre(session.Native), "Recentring");
}
