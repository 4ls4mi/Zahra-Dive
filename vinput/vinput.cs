// vinput core: background input for one window, without the user's cursor or focus.
// Only PostMessage / UI Automation (in vinput.ps1) / PrintWindow are used. By design this file never calls
// SetCursorPos, SendInput, mouse_event, keybd_event, SetForegroundWindow or AttachThreadInput.
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Threading;
using System.Drawing; using System.Drawing.Imaging;

public class VWin { public long Hwnd; public int Pid; public string Title; public string Class; public int X, Y, W, H; public bool Minimized; }

public static class VIn {
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct GUITHREADINFO { public int cbSize, flags; public IntPtr hwndActive, hwndFocus, hwndCapture, hwndMenuOwner, hwndMoveSize, hwndCaret; public RECT rcCaret; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct STARTUPINFO {
        public int cb; public string lpReserved, lpDesktop, lpTitle; public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError; }
    [StructLayout(LayoutKind.Sequential)] struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }
    delegate bool EnumProc(IntPtr h, IntPtr l);

    [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);            // read only
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();       // read only
    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);  // W: WM_CHAR keeps the whole character (Arabic, emoji)
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint c, uint t);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint tid, ref GUITHREADINFO g);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr h);
    [DllImport("user32.dll")] static extern int GetAwarenessFromDpiAwarenessContext(IntPtr c);
    [DllImport("user32.dll")] static extern uint GetDpiForSystem();
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int size);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr OpenProcess(uint a, bool inherit, uint pid);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr p, uint a, out IntPtr t);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool GetTokenInformation(IntPtr t, int cls, out int info, int len, out int ret);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcess(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);

    public static int LastErr;
    public static long LastTarget;
    public static string LastClass = "";
    /// Kill switch: while this file exists every action stops at its next step ("vinput stop" creates it).
    public static string StopFile = "";
    public const string StopMsg = "stopped by the kill switch (vinput stop / the stop file)";
    public static bool Stopped() { return StopFile != "" && System.IO.File.Exists(StopFile); }

    public static int[] Cursor() { POINT p; GetCursorPos(out p); return new int[] { p.X, p.Y }; }

    public static List<VWin> Windows() {
        var list = new List<VWin>();
        EnumWindows(delegate (IntPtr h, IntPtr l) {
            if (!IsWindowVisible(h)) return true;
            var sb = new StringBuilder(512); GetWindowText(h, sb, 512); if (sb.Length == 0) return true;
            int cloaked = 0; DwmGetWindowAttribute(h, 14, out cloaked, 4); if (cloaked != 0) return true;
            var cb = new StringBuilder(256); GetClassName(h, cb, 256);
            uint pid; GetWindowThreadProcessId(h, out pid); RECT r; GetWindowRect(h, out r);
            list.Add(new VWin { Hwnd = h.ToInt64(), Pid = (int)pid, Title = sb.ToString(), Class = cb.ToString(), X = r.L, Y = r.T, W = r.R - r.L, H = r.B - r.T, Minimized = IsIconic(h) });
            return true;
        }, IntPtr.Zero);
        return list;
    }

    public static string ClassOf(IntPtr h) { var cb = new StringBuilder(256); GetClassName(h, cb, 256); return cb.ToString(); }

    // DPI-unaware windows work in scaled-down units; everything here is in real pixels (the screenshot's pixels).
    public static double Scale(IntPtr h) {
        try { if (GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(h)) == 0) return GetDpiForSystem() / 96.0; } catch { }
        return 1.0;
    }
    /// Client area of the window on screen: x, y, width, height (real pixels).
    public static int[] Client(IntPtr h) {
        POINT o = new POINT(); ClientToScreen(h, ref o); RECT c; GetClientRect(h, out c); double f = Scale(h);
        return new int[] { o.X, o.Y, (int)Math.Round(c.R * f), (int)Math.Round(c.B * f) };
    }

    static IntPtr L(int x, int y) { return (IntPtr)(((y & 0xFFFF) << 16) | (x & 0xFFFF)); }
    static bool P(IntPtr h, uint m, long w, IntPtr l) {
        if (PostMessage(h, m, (IntPtr)w, l)) return true;
        LastErr = Marshal.GetLastWin32Error(); return false;
    }
    static string Fail() {
        return LastErr == 5 ? "access denied: the target runs at a higher integrity level (administrator), so Windows (UIPI) blocks background messages to it"
                            : "PostMessage failed, Windows error " + LastErr;
    }

    /// The deepest child window under client point (x, y) of top, and that point in the child's own coordinates.
    public static IntPtr At(IntPtr top, int x, int y, out int lx, out int ly) {
        int[] c = Client(top); POINT s = new POINT(); s.X = c[0] + x; s.Y = c[1] + y; IntPtr cur = top;
        // geometric walk (ChildWindowFromPointEx answers NULL for a layered ghost-restored window): the topmost visible,
        // enabled child whose rectangle holds the point, then the same inside it
        for (int i = 0; i < 32; i++) {
            IntPtr hit = IntPtr.Zero;
            for (IntPtr ch = GetWindow(cur, 5); ch != IntPtr.Zero; ch = GetWindow(ch, 2)) {      // GW_CHILD, then GW_HWNDNEXT (z-order)
                if (!IsWindowVisible(ch) || !IsWindowEnabled(ch)) continue;
                RECT r; GetWindowRect(ch, out r);
                if (s.X >= r.L && s.X < r.R && s.Y >= r.T && s.Y < r.B) { hit = ch; break; }
            }
            if (hit == IntPtr.Zero) break; cur = hit;
        }
        ToChild(top, cur, x, y, out lx, out ly);
        LastTarget = cur.ToInt64(); LastClass = ClassOf(cur);
        return cur;
    }
    static void ToChild(IntPtr top, IntPtr child, int x, int y, out int lx, out int ly) {
        // ScreenToClient already answers in the child's own units (logical for DPI-unaware windows): no second scaling
        int[] c = Client(top); POINT s = new POINT(); s.X = c[0] + x; s.Y = c[1] + y; ScreenToClient(child, ref s);
        lx = s.X; ly = s.Y;
    }

    /// kind: click | double | down | up | move | drag. Returns "" when every message was delivered, else the reason.
    public static string Mouse(IntPtr top, string kind, string button, int x, int y, int x2, int y2, int steps, int hold) {
        uint dn = 0x201, up = 0x202, dbl = 0x203; long mk = 1;
        if (button == "right") { dn = 0x204; up = 0x205; dbl = 0x206; mk = 2; }
        else if (button == "middle") { dn = 0x207; up = 0x208; dbl = 0x209; mk = 0x10; }
        LastErr = 0; int lx, ly; IntPtr t = At(top, x, y, out lx, out ly);
        if (!P(t, 0x200, 0, L(lx, ly))) return Fail();                       // hover first, as a real pointer would
        if (kind == "move") return "";
        if (kind == "up") return P(t, up, 0, L(lx, ly)) ? "" : Fail();
        Thread.Sleep(15);
        if (!P(t, dn, mk, L(lx, ly))) return Fail();
        if (kind == "down") return "";
        if (kind == "drag") {
            int n = Math.Max(1, steps);
            for (int i = 1; i <= n; i++) {
                int qx, qy; ToChild(top, t, x + (x2 - x) * i / n, y + (y2 - y) * i / n, out qx, out qy);
                if (Stopped()) { P(t, up, 0, L(qx, qy)); return StopMsg; }
                if (!P(t, 0x200, mk, L(qx, qy))) return Fail(); Thread.Sleep(16);
            }
            int fx, fy; ToChild(top, t, x2, y2, out fx, out fy); Thread.Sleep(hold);
            return P(t, up, 0, L(fx, fy)) ? "" : Fail();
        }
        Thread.Sleep(hold);
        if (!P(t, up, 0, L(lx, ly))) return Fail();
        if (kind == "double") {
            Thread.Sleep(40);
            if (!P(t, dbl, mk, L(lx, ly))) return Fail(); Thread.Sleep(hold);
            if (!P(t, up, 0, L(lx, ly))) return Fail();
        }
        return "";
    }

    /// Wheel notches at client point (x, y): positive = up (or right when horizontal).
    public static string Wheel(IntPtr top, int x, int y, int notches, bool horizontal) {
        LastErr = 0; int lx, ly; IntPtr t = At(top, x, y, out lx, out ly);
        int[] c = Client(top); double f = Scale(t); int sx = (int)Math.Round((c[0] + x) / f), sy = (int)Math.Round((c[1] + y) / f);
        if (!P(t, 0x200, 0, L(lx, ly))) return Fail();
        int sign = notches < 0 ? -1 : 1;
        for (int i = 0; i < Math.Abs(notches); i++) {
            if (Stopped()) return StopMsg;
            long w = ((long)(sign * 120) & 0xFFFF) << 16;
            if (!P(t, horizontal ? 0x20Eu : 0x20Au, w, L(sx, sy))) return Fail();
            Thread.Sleep(40);
        }
        return "";
    }

    /// The window that has keyboard focus inside the target's own thread (no focus change), else the target.
    public static IntPtr FocusOf(IntPtr top) {
        uint pid; uint tid = GetWindowThreadProcessId(top, out pid);
        var g = new GUITHREADINFO(); g.cbSize = Marshal.SizeOf(g);
        if (GetGUIThreadInfo(tid, ref g) && g.hwndFocus != IntPtr.Zero) return g.hwndFocus;
        return top;
    }

    public static string Key(IntPtr h, int vk, bool ext, int hold, string phase) {
        LastErr = 0; uint sc = MapVirtualKey((uint)vk, 0);
        long down = 1 | ((long)sc << 16) | (ext ? (1L << 24) : 0), up = down | (1L << 30) | (1L << 31);
        if (phase != "up" && !P(h, 0x100, vk, (IntPtr)down)) return Fail();
        if (phase == "down") return "";
        if (phase != "up") Thread.Sleep(hold);
        return P(h, 0x101, vk, (IntPtr)up) ? "" : Fail();
    }

    public static string Chars(IntPtr h, string s, int gap) {
        LastErr = 0;
        foreach (char ch in s) {
            if (Stopped()) return StopMsg;
            if (ch == '\r') continue;
            if (!P(h, 0x102, ch == '\n' ? '\r' : ch, (IntPtr)1)) return Fail();
            if (gap > 0) Thread.Sleep(gap);
        }
        return "";
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, string l, uint flags, uint ms, out IntPtr result);
    /// Classic Win32 controls act on their own messages, which need neither the cursor nor focus.
    public static string ButtonClick(IntPtr h) { LastErr = 0; return P(h, 0x00F5, 0, IntPtr.Zero) ? "" : Fail(); }   // BM_CLICK
    public static string ScrollLines(IntPtr h, int lines, bool horizontal) {                                       // WM_VSCROLL / WM_HSCROLL
        LastErr = 0; uint m = horizontal ? 0x114u : 0x115u; long code = lines < 0 ? 0 : 1;                          // SB_LINEUP/LEFT : SB_LINEDOWN/RIGHT
        for (int i = 0; i < Math.Abs(lines); i++) { if (Stopped()) return StopMsg; if (!P(h, m, code, IntPtr.Zero)) return Fail(); Thread.Sleep(10); }
        P(h, m, 8, IntPtr.Zero); return "";                                                                       // SB_ENDSCROLL
    }
    public static string SetText(IntPtr h, string text) {                                                         // WM_SETTEXT (marshalled by Windows)
        IntPtr r; LastErr = 0;
        if (SendMessageTimeout(h, 0x000C, IntPtr.Zero, text, 0x0002, 3000, out r) == IntPtr.Zero) { LastErr = Marshal.GetLastWin32Error(); return Fail(); }
        return "";
    }

    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT v, int size);
    /// Client origin minus the visible frame's top-left (appctl-style coordinates count from the frame).
    public static int[] FrameOffset(IntPtr h) {
        RECT f; if (DwmGetWindowAttribute(h, 9, out f, 16) != 0) GetWindowRect(h, out f);
        int[] c = Client(h); return new int[] { c[0] - f.L, c[1] - f.T };
    }
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
    /// Put a window on top of the normal windows so the user can see it, WITHOUT activating it: keyboard focus and the
    /// cursor stay with the user (SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW).
    public static bool RaiseNoActivate(IntPtr h) { return SetWindowPos(h, IntPtr.Zero, 0, 0, 0, 0, 0x0010 | 0x0002 | 0x0001 | 0x0040); }

    // ---- minimized windows: "ghost restore" for actions that need a drawn client area (points, keys, captures) ----
    // The window is made fully transparent and click-through first (WS_EX_LAYERED | WS_EX_TRANSPARENT, alpha 0), its
    // restore animation is switched off, then it is restored IN PLACE without activation, acted on, minimized again
    // without activation, and given back its exact placement, extended style and layered attributes. Nothing becomes
    // visible, focus and cursor stay. A state file lets the next vinput run repair a window if this one is killed.
    [StructLayout(LayoutKind.Sequential)] public struct WP { public int len, flags, show; public POINT minPos, maxPos; public RECT normal; }
    [DllImport("user32.dll")] static extern bool GetWindowPlacement(IntPtr h, ref WP p);
    [DllImport("user32.dll")] static extern bool SetWindowPlacement(IntPtr h, ref WP p);
    [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr h, int a, ref int v, int size);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern bool RedrawWindow(IntPtr h, IntPtr r, IntPtr rgn, uint flags);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] static extern int SetWindowLong(IntPtr h, int i, int v);
    [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr h, out uint key, out byte alpha, out uint flags);
    [DllImport("user32.dll")] static extern bool SetLayeredWindowAttributes(IntPtr h, uint key, byte alpha, uint flags);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromRect(ref RECT r, uint flags);
    public static WP Placement(IntPtr h) { var p = new WP(); p.len = Marshal.SizeOf(typeof(WP)); GetWindowPlacement(h, ref p); return p; }
    public static string PlacementText(IntPtr h) {
        var p = Placement(h); uint k = 0, f = 0; byte a = 0; bool lay = (GetWindowLong(h, -20) & 0x80000) != 0 && GetLayeredWindowAttributes(h, out k, out a, out f);
        return string.Format("flags={0} show={1} min={2},{3} max={4},{5} normal={6},{7},{8},{9} exstyle=0x{10:X} layered={11}",
            p.flags, p.show, p.minPos.X, p.minPos.Y, p.maxPos.X, p.maxPos.Y, p.normal.L, p.normal.T, p.normal.R, p.normal.B, GetWindowLong(h, -20),
            lay ? (k + "/" + a + "/" + f) : "-");
    }
    /// True while the window is invisible to the user: minimized, or a ghost (layered with alpha 0).
    public static bool Invisible(IntPtr h) {
        if (IsIconic(h) || !IsWindowVisible(h)) return true; uint k, f; byte a;
        return (GetWindowLong(h, -20) & 0x80000) != 0 && GetLayeredWindowAttributes(h, out k, out a, out f) && (f & 2) != 0 && a == 0;
    }
    public static bool OffAllMonitors(IntPtr h) { RECT r; GetWindowRect(h, out r); return MonitorFromRect(ref r, 0) == IntPtr.Zero; }
    public static bool GhostBegin(IntPtr h, string stateFile, int settleMs) {
        if (!IsIconic(h)) return false;
        int ex = GetWindowLong(h, -20); uint key = 0, lf = 0; byte alpha = 255; bool hadLayer = (ex & 0x80000) != 0 && GetLayeredWindowAttributes(h, out key, out alpha, out lf);
        System.IO.File.WriteAllText(stateFile, string.Join(" ", new string[] { h.ToInt64().ToString(), System.Diagnostics.Process.GetCurrentProcess().Id.ToString(),
            ex.ToString(), hadLayer ? "1" : "0", key.ToString(), alpha.ToString(), lf.ToString() }));
        SetWindowLong(h, -20, ex | 0x80000 | 0x20);                                   // WS_EX_LAYERED | WS_EX_TRANSPARENT (click-through)
        SetLayeredWindowAttributes(h, 0, 0, 2);                                        // LWA_ALPHA, alpha 0: invisible
        int one = 1; DwmSetWindowAttribute(h, 3, ref one, 4);                          // DWMWA_TRANSITIONS_FORCEDISABLED: no restore animation
        ShowWindow(h, 4);                                                              // SW_SHOWNOACTIVATE, in place
        for (int i = 0; i < 40 && IsIconic(h); i++) Thread.Sleep(15);
        RedrawWindow(h, IntPtr.Zero, IntPtr.Zero, 0x0001 | 0x0100 | 0x0080 | 0x0004);  // INVALIDATE | UPDATENOW | ALLCHILDREN | ERASE
        Thread.Sleep(Math.Max(0, settleMs));
        return true;
    }
    /// Put a ghost-restored window back: minimized without activation, original extended style and layering. Safe twice.
    public static bool GhostEnd(string stateFile) {
        if (!System.IO.File.Exists(stateFile)) return false;
        string[] v = System.IO.File.ReadAllText(stateFile).Trim().Split(' ');
        IntPtr h = (IntPtr)long.Parse(v[0]);
        if (IsWindow(h)) {
            ShowWindow(h, 7);                                                          // SW_SHOWMINNOACTIVE (still invisible meanwhile)
            for (int i = 0; i < 40 && !IsIconic(h); i++) Thread.Sleep(15);
            int ex = int.Parse(v[2]);
            if (v[3] == "1") { SetWindowLong(h, -20, ex); SetLayeredWindowAttributes(h, uint.Parse(v[4]), byte.Parse(v[5]), uint.Parse(v[6])); }
            else { SetLayeredWindowAttributes(h, 0, 255, 2); SetWindowLong(h, -20, ex); }
            int zero = 0; DwmSetWindowAttribute(h, 3, ref zero, 4);
        }
        System.IO.File.Delete(stateFile); return true;
    }
    public static int GhostOwner(string stateFile) { try { return int.Parse(System.IO.File.ReadAllText(stateFile).Trim().Split(' ')[1]); } catch { return 0; } }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string title);

    public static string Close(IntPtr h) { LastErr = 0; return P(h, 0x10, 0, IntPtr.Zero) ? "" : Fail(); }

    /// Client area as the window draws it, even behind other windows (PrintWindow, full content).
    public static Bitmap Capture(IntPtr h) {
        RECT w; GetWindowRect(h, out w); int W = w.R - w.L, H = w.B - w.T; if (W <= 0 || H <= 0) return null;
        var full = new Bitmap(W, H, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(full)) { IntPtr dc = g.GetHdc(); if (!PrintWindow(h, dc, 2)) PrintWindow(h, dc, 0); g.ReleaseHdc(dc); }
        int[] c = Client(h); int ox = c[0] - w.L, oy = c[1] - w.T, cw = Math.Min(c[2], W - Math.Max(0, ox)), chh = Math.Min(c[3], H - Math.Max(0, oy));
        if (ox < 0 || oy < 0 || cw <= 0 || chh <= 0) return full;
        var crop = full.Clone(new Rectangle(ox, oy, cw, chh), PixelFormat.Format32bppArgb); full.Dispose(); return crop;
    }
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr dst, int x, int y, int w, int h, IntPtr src, int sx, int sy, uint rop);
    /// What is visible on screen in a region, layered windows (the AI cursor overlay) included (SRCCOPY | CAPTUREBLT).
    public static Bitmap Screen(int x, int y, int w, int h) {
        var b = new Bitmap(w, h, PixelFormat.Format32bppArgb); IntPtr sdc = GetDC(IntPtr.Zero);
        using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); BitBlt(dc, 0, 0, w, h, sdc, x, y, 0x00CC0020 | 0x40000000); g.ReleaseHdc(dc); }
        ReleaseDC(IntPtr.Zero, sdc); return b;
    }
    static Bitmap Small(Bitmap b) {
        int w = 160, h = Math.Max(1, b.Height * 160 / Math.Max(1, b.Width)); var s = new Bitmap(w, h, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(s)) g.DrawImage(b, 0, 0, w, h); return s;
    }
    /// True when the capture is one flat colour (the app draws in a way PrintWindow cannot see, or it is minimized).
    public static bool Blank(Bitmap b) {
        if (b == null) return true;
        using (var s = Small(b)) { Color c0 = s.GetPixel(0, 0);
            for (int y = 0; y < s.Height; y++) for (int x = 0; x < s.Width; x++) { Color c = s.GetPixel(x, y);
                if (Math.Abs(c.R - c0.R) + Math.Abs(c.G - c0.G) + Math.Abs(c.B - c0.B) > 12) return false; } }
        return true;
    }
    /// Share of the picture (0..1) that changed between two captures.
    public static double Diff(Bitmap a, Bitmap b) {
        if (a == null || b == null) return -1; if (a.Width != b.Width || a.Height != b.Height) return 1;
        using (var sa = Small(a)) using (var sb = Small(b)) {
            int n = 0, tot = sa.Width * sa.Height;
            for (int y = 0; y < sa.Height; y++) for (int x = 0; x < sa.Width; x++) { Color p = sa.GetPixel(x, y), q = sb.GetPixel(x, y);
                if (Math.Abs(p.R - q.R) + Math.Abs(p.G - q.G) + Math.Abs(p.B - q.B) > 30) n++; }
            return (double)n / tot;
        }
    }

    /// 1 = runs elevated, 0 = not, -1 = cannot tell (usually a protected or elevated process).
    public static int Elevated(int pid) {
        IntPtr p = OpenProcess(0x1000, false, (uint)pid); if (p == IntPtr.Zero) return -1;
        int r = -1; IntPtr t;
        if (OpenProcessToken(p, 0x0008, out t)) { int e, n; if (GetTokenInformation(t, 20, out e, 4, out n)) r = e != 0 ? 1 : 0; CloseHandle(t); }
        CloseHandle(p); return r;
    }

    [StructLayout(LayoutKind.Sequential)] struct SECURITY_ATTRIBUTES { public int nLength; public IntPtr lpSecurityDescriptor; public bool bInheritHandle; }
    [StructLayout(LayoutKind.Sequential)] struct STARTUPINFOEX { public STARTUPINFO StartupInfo; public IntPtr lpAttributeList; }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateFile(string name, uint access, uint share, ref SECURITY_ATTRIBUTES sa, uint disp, uint flags, IntPtr tmpl);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool InitializeProcThreadAttributeList(IntPtr list, int count, int flags, ref IntPtr size);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool UpdateProcThreadAttribute(IntPtr list, uint flags, IntPtr attr, IntPtr val, IntPtr size, IntPtr prev, IntPtr ret);
    [DllImport("kernel32.dll")] static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcess(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFOEX si, out PROCESS_INFORMATION pi);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr h, out int code);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr h, int code);

    /// Run a helper hidden, its output to outFile, inheriting ONLY that file and NUL (an explicit handle list), and wait.
    /// Anything it leaves running (node -> detached Chromium) can never hold the caller's pipes open.
    public static int RunCaptured(string exe, string cmdline, string outFile, int timeoutMs) {
        var sa = new SECURITY_ATTRIBUTES(); sa.nLength = Marshal.SizeOf(sa); sa.bInheritHandle = true;
        IntPtr hOut = CreateFile(outFile, 0x40000000, 7, ref sa, 2, 0x80, IntPtr.Zero);            // GENERIC_WRITE, share all, CREATE_ALWAYS
        IntPtr hIn = CreateFile("NUL", 0x80000000, 7, ref sa, 3, 0, IntPtr.Zero);                  // GENERIC_READ, OPEN_EXISTING
        if (hOut == new IntPtr(-1) || hIn == new IntPtr(-1)) return -Marshal.GetLastWin32Error();
        IntPtr size = IntPtr.Zero; InitializeProcThreadAttributeList(IntPtr.Zero, 1, 0, ref size);
        IntPtr list = Marshal.AllocHGlobal(size); IntPtr handles = Marshal.AllocHGlobal(IntPtr.Size * 2);
        try {
            if (!InitializeProcThreadAttributeList(list, 1, 0, ref size)) return -Marshal.GetLastWin32Error();
            Marshal.WriteIntPtr(handles, 0, hOut); Marshal.WriteIntPtr(handles, IntPtr.Size, hIn);
            if (!UpdateProcThreadAttribute(list, 0, (IntPtr)0x20002, handles, (IntPtr)(IntPtr.Size * 2), IntPtr.Zero, IntPtr.Zero)) return -Marshal.GetLastWin32Error();
            var si = new STARTUPINFOEX(); si.StartupInfo.cb = Marshal.SizeOf(si); si.StartupInfo.dwFlags = 0x100;   // STARTF_USESTDHANDLES
            si.StartupInfo.hStdInput = hIn; si.StartupInfo.hStdOutput = hOut; si.StartupInfo.hStdError = hOut; si.lpAttributeList = list;
            PROCESS_INFORMATION pi;
            if (!CreateProcess(exe, new StringBuilder(cmdline), IntPtr.Zero, IntPtr.Zero, true, 0x00080000 | 0x08000000, IntPtr.Zero, null, ref si, out pi))
                return -Marshal.GetLastWin32Error();
            int code = 1;
            if (WaitForSingleObject(pi.hProcess, (uint)timeoutMs) != 0) { TerminateProcess(pi.hProcess, 124); code = 124; }
            else GetExitCodeProcess(pi.hProcess, out code);
            CloseHandle(pi.hThread); CloseHandle(pi.hProcess); return code;
        } finally { DeleteProcThreadAttributeList(list); Marshal.FreeHGlobal(list); Marshal.FreeHGlobal(handles); CloseHandle(hOut); CloseHandle(hIn); }
    }

    /// Start a program; show 4 = SW_SHOWNOACTIVATE (on screen, focus stays where it is), 1 = normal. Returns the pid or -error.
    public static int Start(string exe, string cmdline, string cwd, short show) {
        var si = new STARTUPINFO(); si.cb = Marshal.SizeOf(si); si.dwFlags = 1; si.wShowWindow = show;
        PROCESS_INFORMATION pi;
        if (!CreateProcess(exe, new StringBuilder(cmdline), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, string.IsNullOrEmpty(cwd) ? null : cwd, ref si, out pi))
            return -Marshal.GetLastWin32Error();
        CloseHandle(pi.hThread); CloseHandle(pi.hProcess); return pi.dwProcessId;
    }
}
