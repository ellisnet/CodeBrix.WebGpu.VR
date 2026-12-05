namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Sprite batches.</summary>
public sealed partial class GraphicsContext
{
    /// <summary>Creates a sprite batch, which draws sprite lists into panels' pictures (<see cref="SpriteBatch.Begin"/>).</summary>
    /// <returns>The sprite batch.</returns>
    public SpriteBatch CreateSpriteBatch()
    {
        ThrowIfClosed();
        return new SpriteBatch(Session);
    }
}
