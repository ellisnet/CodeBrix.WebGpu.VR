using System;
using System.Collections.Generic;

namespace ForestGame.Rules.Sim;

/// <summary>
/// Which obstacles block walking at the player's altitude: each tree, boulder, log or wall blocks only while the
/// player's feet (the play space's floor) are below its top - "not blocked by a tree that is fully below me". The
/// outer boundary always holds (it is not an obstacle here).
/// </summary>
/// <remarks>
/// <para>
/// An obstacle starts blocking as soon as the feet are below its top (so the player can never walk into one they
/// could not enter on the ground) and stops only once the feet are <see cref="Release"/> above it: hovering at a
/// top does not switch it on and off. The application sends the walk area again only when the set changes
/// (<see cref="Version"/>), not every frame.
/// </para>
/// <para>
/// A player resting ON a top (coming down stops exactly there) is not below it, so that obstacle does not block them:
/// they can walk off it.
/// </para>
/// </remarks>
public sealed class Blocking
{
    /// <summary>An obstacle stops blocking once the feet are this far above its top, metres (hysteresis).</summary>
    public const float Release = 0.25f;

    private IReadOnlyList<Collider> _sourceColliders;
    private Walls _sourceWalls;
    private bool[] _colliderOn = Array.Empty<bool>();
    private int[] _cells = Array.Empty<int>();
    private float[] _cellTops = Array.Empty<float>();
    private bool[] _cellOn = Array.Empty<bool>();

    /// <summary>The colliders that block now.</summary>
    public IReadOnlyList<Collider> Colliders { get; private set; } = Array.Empty<Collider>();

    /// <summary>The walls whose cells block now (null: no walls).</summary>
    public Walls Walls { get; private set; }

    /// <summary>Bumped every time the set of blocking obstacles changes.</summary>
    public int Version { get; private set; }

    /// <summary>
    /// The <see cref="Version"/> of the last change that made an obstacle block (or a new level): such a change must
    /// reach the walking at once; a change that only lets obstacles go may wait a moment (keeping them blocking a
    /// little longer is safe).
    /// </summary>
    public int AddedVersion { get; private set; }

    /// <summary>How many obstacles (colliders and wall cells) block now.</summary>
    public int Count { get; private set; }

    /// <summary>How many obstacles (colliders and wall cells) there are in all.</summary>
    public int Total => _colliderOn.Length + _cellOn.Length;

    /// <summary>
    /// Works out which obstacles block a player whose feet are at <paramref name="altitude"/>, among
    /// <paramref name="colliders"/> and the blocked cells of <paramref name="walls"/> (null: none).
    /// </summary>
    /// <param name="altitude">The player's feet above the ground, metres.</param>
    /// <param name="colliders">The level's colliders.</param>
    /// <param name="walls">The level's walls (null: none).</param>
    /// <returns>True when the set changed (and <see cref="Version"/> was bumped).</returns>
    public bool Update(float altitude, IReadOnlyList<Collider> colliders, Walls walls)
    {
        colliders ??= Array.Empty<Collider>();
        bool fresh = !ReferenceEquals(colliders, _sourceColliders) || !ReferenceEquals(walls, _sourceWalls);
        if (fresh)
        {
            _sourceColliders = colliders;
            _sourceWalls = walls;
            _colliderOn = new bool[colliders.Count];
            var cells = new List<int>();
            var tops = new List<float>();
            if (walls != null)
            {
                for (int z = 0; z < walls.Depth; z++)
                {
                    for (int x = 0; x < walls.Width; x++)
                    {
                        if (walls.IsBlocked(x, z))
                        {
                            cells.Add(z * walls.Width + x);
                            tops.Add(walls.TopOf(x, z));
                        }
                    }
                }
            }
            _cells = cells.ToArray();
            _cellTops = tops.ToArray();
            _cellOn = new bool[_cells.Length];
        }
        bool changed = fresh;
        bool added = fresh;
        for (int i = 0; i < _colliderOn.Length; i++)
        {
            if (Decide(ref _colliderOn[i], altitude, colliders[i].Top, fresh))
            {
                changed = true;
                added |= _colliderOn[i];
            }
        }
        for (int i = 0; i < _cellOn.Length; i++)
        {
            if (Decide(ref _cellOn[i], altitude, _cellTops[i], fresh))
            {
                changed = true;
                added |= _cellOn[i];
            }
        }
        if (!changed)
        {
            return false;
        }
        var on = new List<Collider>();
        for (int i = 0; i < _colliderOn.Length; i++)
        {
            if (_colliderOn[i])
            {
                on.Add(colliders[i]);
            }
        }
        Colliders = on;
        int count = on.Count;
        if (walls != null)
        {
            var keep = new HashSet<int>();
            for (int i = 0; i < _cells.Length; i++)
            {
                if (_cellOn[i])
                {
                    keep.Add(_cells[i]);
                }
            }
            Walls = walls.Keeping(keep.Contains);
            count += keep.Count;
        }
        else
        {
            Walls = null;
        }
        Count = count;
        Version++;
        if (added)
        {
            AddedVersion = Version;
        }
        return true;
    }

    /// <summary>Whether one obstacle blocks: on below its top, off only <see cref="Release"/> above it.</summary>
    private static bool Decide(ref bool on, float altitude, float top, bool fresh)
    {
        bool now = fresh ? altitude < top : on ? altitude < top + Release : altitude < top;
        bool changed = now != on;
        on = now;
        return changed;
    }
}
