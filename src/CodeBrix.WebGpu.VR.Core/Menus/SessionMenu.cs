using System;
using System.Collections.Generic;
using System.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The library's hold-MENU menu (<see cref="VrSession.Menu"/>): the library draws and handles it; the application
/// supplies its entries and is told which was chosen.
/// </summary>
/// <remarks>
/// A menu-button hold past a tap fills a ring in front of the eyes and opens the menu (title and entries 2 m ahead,
/// RESUME highlighted); either thumbstick moves the highlight once per push, a ready controller's ray highlights the
/// entry it comes onto, a trigger chooses (after it has been released since the menu opened), a tap or another
/// completed hold closes it. RESUME closes, REALIGN parks the controllers, RECENTRE recentres; every opening, move,
/// close and choice is an event (<see cref="VrEventKind.MenuOpened"/>, ...), and <see cref="FrameInput.MenuOpen"/>
/// says when to pause the world. Every setter is a command.
/// </remarks>
public sealed class SessionMenu
{
    /// <summary>The default title.</summary>
    public const string DefaultTitle = "MENU";

    /// <summary>The default hint under the title.</summary>
    public const string DefaultHint = "STICK OR POINT,\nTRIGGER: CHOOSE";

    private readonly VrSession session;
    private readonly object gate = new object();
    private MenuEntry[] entries = { MenuEntry.Resume, MenuEntry.Realign, MenuEntry.Recentre };
    private string title = DefaultTitle;
    private string hint = DefaultHint;
    private bool enabled = true;

    internal SessionMenu(VrSession session)
    {
        this.session = session;
    }

    /// <summary>The entries, top to bottom (RESUME, REALIGN, RECENTRE by default).</summary>
    public IReadOnlyList<MenuEntry> Entries
    {
        get
        {
            lock (gate)
            {
                return entries;
            }
        }
    }

    /// <summary>The title ("MENU" by default).</summary>
    public string Title
    {
        get => title;
        set
        {
            ArgumentNullException.ThrowIfNull(value);
            lock (gate)
            {
                Send(entries, value, hint);
                title = value;
            }
        }
    }

    /// <summary>The line under the title.</summary>
    public string Hint
    {
        get => hint;
        set
        {
            ArgumentNullException.ThrowIfNull(value);
            lock (gate)
            {
                Send(entries, title, value);
                hint = value;
            }
        }
    }

    /// <summary>Whether a completed hold opens the menu (turning it off closes an open menu).</summary>
    public bool Enabled
    {
        get => enabled;
        set
        {
            NativeCall.Check(NativeMethods.cbhmd_menu_enabled_set(session.Native, Interop.Native.Flag(value)), "Enabling the menu");
            enabled = value;
        }
    }

    /// <summary>
    /// Sets the entries top to bottom: built-ins (<see cref="MenuEntry.Resume"/>, <see cref="MenuEntry.Realign"/>,
    /// <see cref="MenuEntry.Recentre"/>) and the application's own, in any order (at most 64).
    /// </summary>
    /// <param name="newEntries">The entries.</param>
    public void SetEntries(params MenuEntry[] newEntries)
    {
        ArgumentNullException.ThrowIfNull(newEntries);
        MenuEntry[] copy = (MenuEntry[])newEntries.Clone();
        foreach (MenuEntry e in copy)
        {
            ArgumentNullException.ThrowIfNull(e, nameof(newEntries));
        }

        lock (gate)
        {
            Send(copy, title, hint);
            entries = copy;
        }
    }

    /// <summary>Closes the menu without a choice (a command).</summary>
    public void Close() => NativeCall.Check(NativeMethods.cbhmd_menu_close(session.Native), "Closing the menu");

    private unsafe void Send(MenuEntry[] list, string newTitle, string newHint)
    {
        var pool = new List<byte>();
        var native = new NMenuEntry[list.Length];
        for (int i = 0; i < list.Length; i++)
        {
            byte[] label = list[i].IsBuiltIn ? Array.Empty<byte>() : Encoding.UTF8.GetBytes(list[i].Label);
            native[i] = new NMenuEntry { Id = list[i].Id, LabelOffset = (uint)pool.Count, LabelLen = (uint)label.Length };
            pool.AddRange(label);
        }

        byte[] poolBytes = pool.ToArray();
        byte[] titleBytes = Encoding.UTF8.GetBytes(newTitle);
        byte[] hintBytes = Encoding.UTF8.GetBytes(newHint);
        fixed (NMenuEntry* e = native)
        fixed (byte* p = poolBytes)
        fixed (byte* t = titleBytes)
        fixed (byte* h = hintBytes)
        {
            NativeCall.Check(
                NativeMethods.cbhmd_menu_set(session.Native, e, (uint)native.Length, p, (uint)poolBytes.Length, t, (uint)titleBytes.Length, h, (uint)hintBytes.Length),
                "Setting the menu");
        }
    }
}
