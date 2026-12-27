// mousewatch - reports how far the mouse moved sideways (raw counts) while Escape from Tarkov is the
// window in front and the view is being turned.  The minimap uses it to keep the facing arrow live
// between screenshots.
//
// It only listens: Windows "raw input" for the mouse, the title of the window in front, whether the
// mouse pointer is visible and - only while the game is the window in front - whether the movement
// keys named on the command line are held down (and, when asked for, the key that drops the
// backpack, the key that shows the game's exit list and the aim button).  It sees no other keys, never sends
// input, and does not open the game process.
//
//   stdout:  "ready"            once, when listening
//            s, d and k lines end with the sample time in Unix milliseconds.
//            "s 1" / "s 0"      the view is / is no longer being turned by the mouse
//            "d <counts>"       sideways movement since the last line (positive = right)
//            "k <mask>"         movement keys held: 1 forward, 2 back, 4 left, 8 right, 16 sprint,
//                               32 crouch, 64 prone, 128 slow walk, 256 jump, 512 drop backpack,
//                               1024 show the exit list, 2048 aim
//   stdin:   closing it ends the program (so it never outlives the minimap)
//   --keys=<f>;<b>;<l>;<r>;<sprint>;<crouch>;<prone>;<slow>;<jump>;<drop backpack>;<exit list>;<aim>   virtual-key codes to watch
//                               (several per action: comma; an action may be left empty)
//   --probe=<seconds>           print what it sees every 250 ms, then exit (for troubleshooting)
//   --trace                     print one line per tick with everything it sees (for measuring)
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

static class MouseWatch
{
    const uint WM_INPUT = 0x00FF, WM_TIMER = 0x0113, WM_DESTROY = 0x0002;
    const uint RID_INPUT = 0x10000003, RIDEV_INPUTSINK = 0x00000100, RIM_TYPEMOUSE = 0;
    const ushort MOUSE_MOVE_ABSOLUTE = 0x0001;
    const ushort MIDDLE_DOWN = 0x0010, MIDDLE_UP = 0x0020;
    const int CURSOR_SHOWING = 0x00000001;
    const int FLUSH_MS = 25;
    static readonly IntPtr HWND_MESSAGE = new IntPtr(-3);

    [StructLayout(LayoutKind.Sequential)]
    struct RAWINPUTDEVICE { public ushort usUsagePage; public ushort usUsage; public uint dwFlags; public IntPtr hwndTarget; }
    [StructLayout(LayoutKind.Sequential)]
    struct RAWINPUTHEADER { public uint dwType; public uint dwSize; public IntPtr hDevice; public IntPtr wParam; }
    [StructLayout(LayoutKind.Explicit)]
    struct RAWMOUSE
    {
        [FieldOffset(0)] public ushort usFlags;
        [FieldOffset(4)] public ushort usButtonFlags;
        [FieldOffset(6)] public ushort usButtonData;
        [FieldOffset(8)] public uint ulRawButtons;
        [FieldOffset(12)] public int lLastX;
        [FieldOffset(16)] public int lLastY;
        [FieldOffset(20)] public uint ulExtraInformation;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct RAWINPUT { public RAWINPUTHEADER header; public RAWMOUSE mouse; }
    [StructLayout(LayoutKind.Sequential)]
    struct POINT { public int X; public int Y; }
    [StructLayout(LayoutKind.Sequential)]
    struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct CURSORINFO { public int cbSize; public int flags; public IntPtr hCursor; public POINT ptScreenPos; }
    [StructLayout(LayoutKind.Sequential)]
    struct MSG { public IntPtr hwnd; public uint message; public IntPtr wParam; public IntPtr lParam; public uint time; public POINT pt; }
    delegate IntPtr WndProc(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct WNDCLASSEX
    {
        public uint cbSize; public uint style; public WndProc lpfnWndProc; public int cbClsExtra; public int cbWndExtra;
        public IntPtr hInstance; public IntPtr hIcon; public IntPtr hCursor; public IntPtr hbrBackground;
        public string lpszMenuName; public string lpszClassName; public IntPtr hIconSm;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern ushort RegisterClassEx(ref WNDCLASSEX wc);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateWindowEx(uint exStyle, string cls, string name, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr param);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr DefWindowProc(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] static extern int GetMessage(out MSG msg, IntPtr hWnd, uint min, uint max);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessage(ref MSG msg);
    [DllImport("user32.dll")] static extern void PostQuitMessage(int code);
    [DllImport("user32.dll", SetLastError = true)] static extern bool RegisterRawInputDevices(RAWINPUTDEVICE[] devices, uint count, uint size);
    [DllImport("user32.dll")] static extern uint GetRawInputData(IntPtr hRawInput, uint command, out RAWINPUT data, ref uint size, uint headerSize);
    [DllImport("user32.dll")] static extern IntPtr SetTimer(IntPtr hWnd, IntPtr id, uint ms, IntPtr proc);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hWnd, StringBuilder text, int max);
    [DllImport("user32.dll")] static extern bool GetCursorInfo(ref CURSORINFO info);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hWnd, ref POINT pt);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int vKey);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandle(string name);

    static WndProc proc;                 // kept alive for the lifetime of the window
    static StreamWriter stdout;
    static readonly Stopwatch clock = Stopwatch.StartNew();
    static long lastFlush;
    static int acc;                      // sideways counts not yet reported
    static bool middleDown;              // free look: the head turns, the body does not
    static bool active;
    static IntPtr lastFront = IntPtr.Zero;
    static bool lastFrontIsGame;
    static string titlePart = "tarkov";
    static int[][] keyGroups = new int[0][];   // forward, back, left, right, sprint, crouch, prone, slow walk, jump, drop backpack, exit list, aim
    const int TAP_GROUP = 9;                    // from here on: keys that are tapped, not held: a press between two looks still counts
    static int keyMask, lastKeyMask;
    static bool trace; static int traceRaw; static string lastTrace = "";
    // probe mode
    static bool probe; static long probeEnd, probeNext; static int probeCounts, probeRaw;
    static int offX, offY, cursorFlags; static bool frontIsGame;

    static bool IsGameWindow(IntPtr hWnd)
    {
        StringBuilder sb = new StringBuilder(256);
        GetClassName(hWnd, sb, sb.Capacity);
        if (sb.ToString() != "UnityWndClass") return false;
        sb.Length = 0;
        GetWindowText(hWnd, sb, sb.Capacity);
        return sb.ToString().ToLowerInvariant().Contains(titlePart);
    }

    // The game is in front, no mouse pointer is showing and the (hidden) pointer is pinned to the
    // middle of the game window: that is what turning the view looks like from outside.  With the
    // inventory, a menu or the map open, the pointer is visible or wanders off the middle.
    static bool Turning()
    {
        IntPtr front = GetForegroundWindow();
        if (front != lastFront) { lastFront = front; lastFrontIsGame = front != IntPtr.Zero && IsGameWindow(front); }
        frontIsGame = lastFrontIsGame;
        if (!lastFrontIsGame) return false;
        CURSORINFO ci = new CURSORINFO();
        ci.cbSize = Marshal.SizeOf(typeof(CURSORINFO));
        if (!GetCursorInfo(ref ci)) return false;
        cursorFlags = ci.flags;
        RECT rc;
        if (!GetClientRect(front, out rc)) return false;
        POINT c = new POINT(); c.X = (rc.Right - rc.Left) / 2; c.Y = (rc.Bottom - rc.Top) / 2;
        ClientToScreen(front, ref c);
        offX = ci.ptScreenPos.X - c.X; offY = ci.ptScreenPos.Y - c.Y;
        if ((ci.flags & CURSOR_SHOWING) != 0) return false;
        int tol = Math.Max(16, Math.Min(rc.Right - rc.Left, rc.Bottom - rc.Top) / 30);
        return Math.Abs(offX) <= tol && Math.Abs(offY) <= tol;
    }

    // Which of the watched movement keys are down.  Asked only while the game is in front.
    static int Keys()
    {
        int mask = 0;
        for (int g = 0; g < keyGroups.Length; g++)
            foreach (int vk in keyGroups[g])
            {
                int st = GetAsyncKeyState(vk);
                // bit 15: down now.  bit 0: was pressed since the last time it was asked (a quick tap)
                if ((st & 0x8000) != 0 || (g >= TAP_GROUP && (st & 1) != 0)) { mask |= 1 << g; break; }
            }
        return mask;
    }

    static void Flush()
    {
        lastFlush = clock.ElapsedMilliseconds;
        bool now = Turning();
        int moved = acc; acc = 0;
        keyMask = frontIsGame ? Keys() : 0;
        if (trace)
        {
            // time, game in front, pointer flags, pointer offset from the window centre, turning,
            // raw sideways counts, counts without free look, keys held, free look
            string state = (frontIsGame ? 1 : 0) + " " + (frontIsGame ? cursorFlags : -1) + " " + (frontIsGame ? offX : 0) + " " + (frontIsGame ? offY : 0) + " " + (now ? 1 : 0);
            string rest = keyMask + " " + (middleDown ? 1 : 0);
            if (traceRaw != 0 || moved != 0 || state + rest != lastTrace)
                stdout.WriteLine("t " + lastFlush + " " + state + " " + traceRaw + " " + moved + " " + rest);
            lastTrace = state + rest; traceRaw = 0;
            return;
        }
        if (probe)
        {
            if (now) probeCounts += moved;
            if (lastFlush >= probeNext)
            {
                probeNext = lastFlush + 250;
                stdout.WriteLine("game-in-front=" + (frontIsGame ? 1 : 0) + " pointer-visible=" + (frontIsGame ? (cursorFlags & CURSOR_SHOWING).ToString() : "-") +
                    " off-centre=" + (frontIsGame ? (offX + "," + offY) : "-") + " turning=" + (now ? 1 : 0) +
                    " counted=" + probeCounts + " raw=" + probeRaw + " free-look=" + (middleDown ? 1 : 0) + " keys=" + keyMask);
                probeCounts = 0; probeRaw = 0;
            }
            if (lastFlush >= probeEnd) PostQuitMessage(0);
            return;
        }
        int held = now ? keyMask : 0;   // with the pointer showing (inventory, menus) the keys do not move you
        if (now == active && (!now || moved == 0) && held == lastKeyMask) return;
        // Keep the sample time even if Electron is busy and reads a batch of lines later.
        long at = (DateTime.UtcNow.Ticks - 621355968000000000L) / TimeSpan.TicksPerMillisecond;
        if (now != active) { active = now; stdout.WriteLine((now ? "s 1 " : "s 0 ") + at); }
        if (now && moved != 0) stdout.WriteLine("d " + moved + " " + at);
        if (held != lastKeyMask) { lastKeyMask = held; stdout.WriteLine("k " + held + " " + at); }
    }

    static IntPtr Handle(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam)
    {
        if (msg == WM_INPUT)
        {
            RAWINPUT ri;
            uint size = (uint)Marshal.SizeOf(typeof(RAWINPUT));
            uint got = GetRawInputData(lParam, RID_INPUT, out ri, ref size, (uint)Marshal.SizeOf(typeof(RAWINPUTHEADER)));
            if (got != 0xFFFFFFFF && got != 0 && ri.header.dwType == RIM_TYPEMOUSE)
            {
                ushort b = ri.mouse.usButtonFlags;
                if ((b & MIDDLE_DOWN) != 0) middleDown = true;
                if ((b & MIDDLE_UP) != 0) middleDown = false;
                if ((ri.mouse.usFlags & MOUSE_MOVE_ABSOLUTE) == 0)
                {
                    if (probe) probeRaw += ri.mouse.lLastX;
                    if (trace) traceRaw += ri.mouse.lLastX;
                    if (!middleDown) acc += ri.mouse.lLastX;
                }
            }
            if (clock.ElapsedMilliseconds - lastFlush >= FLUSH_MS) Flush();
            return DefWindowProc(hWnd, msg, wParam, lParam);
        }
        if (msg == WM_TIMER) { if (clock.ElapsedMilliseconds - lastFlush >= FLUSH_MS) Flush(); return IntPtr.Zero; }
        if (msg == WM_DESTROY) { PostQuitMessage(0); return IntPtr.Zero; }
        return DefWindowProc(hWnd, msg, wParam, lParam);
    }

    static int Main(string[] args)
    {
        int probeSeconds = 0;
        foreach (string a in args)
        {
            if (a.StartsWith("--probe=")) int.TryParse(a.Substring(8), out probeSeconds);
            else if (a.StartsWith("--title=") && a.Length > 8) titlePart = a.Substring(8).ToLowerInvariant();
            else if (a == "--trace") trace = true;
            else if (a.StartsWith("--keys="))
            {
                string[] groups = a.Substring(7).Split(';');
                keyGroups = new int[Math.Min(groups.Length, 12)][];
                for (int g = 0; g < keyGroups.Length; g++)
                {
                    System.Collections.Generic.List<int> list = new System.Collections.Generic.List<int>();
                    foreach (string part in groups[g].Split(',')) { int vk; if (int.TryParse(part, out vk) && vk > 0 && vk < 256) list.Add(vk); }
                    keyGroups[g] = list.ToArray();
                }
            }
        }
        probe = probeSeconds > 0;
        probeEnd = probeSeconds * 1000L;
        stdout = new StreamWriter(Console.OpenStandardOutput(), new ASCIIEncoding());
        stdout.AutoFlush = true;
        SetProcessDPIAware();

        proc = Handle;
        WNDCLASSEX wc = new WNDCLASSEX();
        wc.cbSize = (uint)Marshal.SizeOf(typeof(WNDCLASSEX));
        wc.lpfnWndProc = proc;
        wc.hInstance = GetModuleHandle(null);
        wc.lpszClassName = "TarkovMinimapMouseWatch";
        if (RegisterClassEx(ref wc) == 0) { Console.Error.WriteLine("RegisterClassEx failed: " + Marshal.GetLastWin32Error()); return 2; }
        IntPtr hwnd = CreateWindowEx(0, wc.lpszClassName, "", 0, 0, 0, 0, 0, HWND_MESSAGE, IntPtr.Zero, wc.hInstance, IntPtr.Zero);
        if (hwnd == IntPtr.Zero) { Console.Error.WriteLine("CreateWindowEx failed: " + Marshal.GetLastWin32Error()); return 2; }

        RAWINPUTDEVICE[] dev = new RAWINPUTDEVICE[1];
        dev[0].usUsagePage = 0x01; dev[0].usUsage = 0x02;   // generic desktop / mouse
        dev[0].dwFlags = RIDEV_INPUTSINK;                   // keep receiving while another window has focus
        dev[0].hwndTarget = hwnd;
        if (!RegisterRawInputDevices(dev, 1, (uint)Marshal.SizeOf(typeof(RAWINPUTDEVICE)))) { Console.Error.WriteLine("RegisterRawInputDevices failed: " + Marshal.GetLastWin32Error()); return 3; }
        SetTimer(hwnd, new IntPtr(1), 15, IntPtr.Zero);

        if (!probe)
        {
            Thread watch = new Thread(delegate ()
            {
                try { Stream s = Console.OpenStandardInput(); byte[] buf = new byte[64]; while (s.Read(buf, 0, buf.Length) > 0) { } } catch (Exception) { }
                Environment.Exit(0);   // the minimap is gone
            });
            watch.IsBackground = true;
            watch.Start();
        }
        stdout.WriteLine("ready");
        MSG m;
        while (GetMessage(out m, IntPtr.Zero, 0, 0) > 0) DispatchMessage(ref m);
        return 0;
    }
}
