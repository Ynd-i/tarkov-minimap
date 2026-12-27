// shotkey.exe - presses the game's screenshot key once, for Tarkov Minimap's automatic screenshots.
//
// Unlike mousewatch.exe this program SENDS input: one simulated key press, through Windows, to
// whatever window is in front. It is only started when "Take the screenshots for me" is switched
// on in the minimap's settings, and it presses nothing unless the game is the window in front,
// the mouse pointer is hidden (in raid, not in the inventory or a menu) and the fire button is up.
// It does not open the game process.
//
//   --vk=<code>      Windows virtual-key code of the screenshot key (required)
//   --title=<text>   part of the game window's title (default "tarkov")
//   stdout:  "ok <unix ms of the press>"   or   "skip <front|pointer|firing|key>"

using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

static class ShotKey
{
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct CURSORINFO { public int cbSize; public int flags; public IntPtr hCursor; public POINT ptScreenPos; }
    [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)] struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTUNION u; }

    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint mapType);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll")] static extern bool GetCursorInfo(ref CURSORINFO ci);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int vKey);

    const uint INPUT_KEYBOARD = 1, KEYEVENTF_EXTENDEDKEY = 1, KEYEVENTF_KEYUP = 2;
    const int CURSOR_SHOWING = 1, VK_LBUTTON = 1;
    // keys Windows marks as "extended"
    static readonly int[] Extended = { 33, 34, 35, 36, 37, 38, 39, 40, 44, 45, 46, 111, 144, 163, 165 };

    static bool Key(ushort vk, bool up)
    {
        INPUT[] one = new INPUT[1];
        one[0].type = INPUT_KEYBOARD;
        one[0].u.ki.wVk = vk;
        one[0].u.ki.wScan = (ushort)MapVirtualKey(vk, 0);
        one[0].u.ki.dwFlags = (up ? KEYEVENTF_KEYUP : 0) | (Array.IndexOf(Extended, (int)vk) >= 0 ? KEYEVENTF_EXTENDEDKEY : 0);
        return SendInput(1, one, Marshal.SizeOf(typeof(INPUT))) == 1;
    }

    static int Main(string[] args)
    {
        int vk = 0; string titlePart = "tarkov";
        foreach (string a in args)
        {
            if (a.StartsWith("--vk=")) int.TryParse(a.Substring(5), out vk);
            else if (a.StartsWith("--title=") && a.Length > 8) titlePart = a.Substring(8).ToLowerInvariant();
        }
        if (vk <= 0 || vk > 255) { Console.WriteLine("skip key"); return 2; }

        IntPtr front = GetForegroundWindow();
        StringBuilder sb = new StringBuilder(256);
        bool game = false;
        if (front != IntPtr.Zero)
        {
            GetClassName(front, sb, sb.Capacity);
            if (sb.ToString() == "UnityWndClass")
            {
                sb.Length = 0;
                GetWindowText(front, sb, sb.Capacity);
                game = sb.ToString().ToLowerInvariant().Contains(titlePart);
            }
        }
        if (!game) { Console.WriteLine("skip front"); return 1; }

        CURSORINFO ci = new CURSORINFO();
        ci.cbSize = Marshal.SizeOf(typeof(CURSORINFO));
        if (!GetCursorInfo(ref ci) || (ci.flags & CURSOR_SHOWING) != 0) { Console.WriteLine("skip pointer"); return 1; }
        if ((GetAsyncKeyState(VK_LBUTTON) & 0x8000) != 0) { Console.WriteLine("skip firing"); return 1; }

        long at = (long)(DateTime.UtcNow - new DateTime(1970, 1, 1, 0, 0, 0, DateTimeKind.Utc)).TotalMilliseconds;
        if (!Key((ushort)vk, false)) { Console.WriteLine("skip key"); return 2; }
        Thread.Sleep(35);
        Key((ushort)vk, true);
        Console.WriteLine("ok " + at);
        return 0;
    }
}
