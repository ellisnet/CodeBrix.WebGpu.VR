using System;
using System.Collections.Generic;
using System.Numerics;
using System.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the sprite batch: the canvas and the command that sends the list.</summary>
/// <remarks>
/// The native side draws the list on the GPU into the panel's canvas once when the list changes or an animated texture in
/// it shows a new frame - never per eye (a 640 x 400 canvas redrawn every frame costs about 0.1 ms on the development
/// GPU). The canvas is transparent where nothing is drawn. The batch has no native object of its own
/// (<see cref="GraphicsResource.Handle"/> 0): the list belongs to the panel.
/// </remarks>
public sealed partial class SpriteBatch : GraphicsResource
{
    /// <summary>The canvas resolution used when <see cref="CanvasSize"/> is empty: pixels per metre of the panel's size.</summary>
    public const float DefaultPixelsPerMetre = 1000f;

    internal SpriteBatch(VrSession session)
        : base(session, 0, "sprite batch")
    {
    }

    /// <summary>
    /// The canvas the list is drawn into, pixels (1 to 8192 a side; VR addition: source A's target size). Empty (the
    /// default): <see cref="DefaultPixelsPerMetre"/> pixels per metre of the panel's size.
    /// </summary>
    public System.Drawing.Size CanvasSize { get; set; }

    private static System.Drawing.Size DefaultCanvas(Vector2 metres) => new System.Drawing.Size(
        Math.Clamp((int)MathF.Round(metres.X * DefaultPixelsPerMetre), 1, 8192),
        Math.Clamp((int)MathF.Round(metres.Y * DefaultPixelsPerMetre), 1, 8192));

    private static uint BlendNumber(BlendPreset blend) => blend switch
    {
        BlendPreset.Opaque => 0u,
        BlendPreset.AlphaBlend => 1u,
        BlendPreset.PremultipliedAlpha => 2u,
        BlendPreset.Additive => 3u,
        BlendPreset.Multiply => 4u,
        BlendPreset.PremultipliedAdditive => 5u,
        BlendPreset.PremultipliedMultiply => 6u,
        _ => 1u,
    };

    private static ulong TextureHandle(object texture)
    {
        switch (texture)
        {
            case GpuTexture gpu:
                gpu.ThrowIfDisposed();
                if (gpu.IsModelTexture)
                {
                    throw new ArgumentException("A model's own texture cannot be drawn by a sprite batch: it lives inside its model.");
                }

                return gpu.Handle;
            case AnimatedTexture animated:
                animated.ThrowIfDisposed();
                return animated.Handle;
            default:
                return 0;
        }
    }

    partial void OnEnd()
    {
        List<SpriteRecord> records = Records;
        NSprite[] sprites = new NSprite[records.Count];
        List<byte> pool = new List<byte>();
        for (int index = 0; index < sprites.Length; index++)
        {
            sprites[index] = ToNative(records[index], pool);
        }

        Send(sprites, pool.ToArray());
    }

    private static unsafe NSprite ToNative(SpriteRecord r, List<byte> pool)
    {
        NSprite n = new NSprite
        {
            Kind = (uint)r.Kind,
            Texture = TextureHandle(r.Texture),
            Thickness = r.Thickness,
            Segments = (uint)Math.Max(r.Segments, 0),
            Transform = NMat3x2.From(r.Transform),
            TextSize = r.TextSize,
        };
        n.Dest[0] = r.Dest.X;
        n.Dest[1] = r.Dest.Y;
        n.Dest[2] = r.Dest.Width;
        n.Dest[3] = r.Dest.Height;
        n.Source[0] = r.Source.X;
        n.Source[1] = r.Source.Y;
        n.Source[2] = r.Source.Width;
        n.Source[3] = r.Source.Height;
        for (int corner = 0; corner < 4; corner++)
        {
            n.Points[corner * 2] = r.Points[corner].X;
            n.Points[(corner * 2) + 1] = r.Points[corner].Y;
        }

        n.Color[0] = r.Color.R;
        n.Color[1] = r.Color.G;
        n.Color[2] = r.Color.B;
        n.Color[3] = r.Color.A;
        if (r.Kind == SpriteRecordKind.Text)
        {
            n.Font = r.Font.Handle;
            byte[] text = Encoding.UTF8.GetBytes(r.Text);
            n.TextOffset = (uint)pool.Count;
            n.TextLen = (uint)text.Length;
            pool.AddRange(text);
        }

        return n;
    }

    private unsafe void Send(NSprite[] sprites, byte[] pool)
    {
        ThrowIfDisposed();
        Panel panel = Panel;
        uint flags = UseNearestFiltering ? 1u : 0u;
        // The panel shows the sprites from now on (one picture): drawings it showed are let go.
        panel.OtherContentShown();
        fixed (NSprite* s = sprites)
        fixed (byte* p = pool)
        {
            NativeCall.Check(
                NativeMethods.cbhmd_panel_sprites_set(Session.Native, panel.Handle, (uint)Canvas.Width, (uint)Canvas.Height, BlendNumber(Blend), sprites.Length > 0 ? s : null, (uint)sprites.Length, pool.Length > 0 ? p : null, (uint)pool.Length, flags),
                "Setting a panel's sprites");
        }
    }
}
