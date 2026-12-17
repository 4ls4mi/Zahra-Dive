// aicursor: the AI's marker ("Glass pill" design: a soft gradient pointer and a dark glass pill with the AI's colour dot,
// its name and what it is doing, then "done"), drawn ONLY INSIDE the window the AI controls - never on the desktop.
// One marker process per target window. Its window is layered, click-through, never activates and is NOT topmost:
// it is kept directly above the target in the z-order (so any window covering the target covers it too), clipped to
// the target's client area by Tick, follows it when moved or resized, and is hidden while the target is minimized,
// hidden, cloaked or off every monitor; when the user shows the target again it reappears at the last action point.
// No SetCursorPos / SendInput / mouse_event / ShowCursor / SetForegroundWindow / HWND_TOPMOST here.
// Usage: aicursor --target <hwnd> --state <file>
//   state file lines: x, y, #RRGGBB, agent, label, client|frame, stamp. The marker exits when the file is deleted
//   (vinput marker off) or the target window is gone. Without --target nothing is drawn (no desktop fallback).
using System; using System.Drawing; using System.Drawing.Drawing2D; using System.Drawing.Imaging; using System.Drawing.Text;
using System.Runtime.InteropServices; using System.Windows.Forms; using System.IO;

public static class AiCursorArt {
    public static GraphicsPath Pill(RectangleF r, float rad) { var p = new GraphicsPath(); float d = rad * 2; p.AddArc(r.X, r.Y, d, d, 180, 90); p.AddArc(r.Right - d, r.Y, d, d, 270, 90); p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90); p.AddArc(r.X, r.Bottom - d, d, d, 90, 90); p.CloseFigure(); return p; }
    public static GraphicsPath Pointer(float x, float y, float s) {
        var p = new GraphicsPath();
        p.AddBezier(x, y, x + 1 * s, y + 7 * s, x + 2 * s, y + 13 * s, x + 3.2f * s, y + 19 * s);
        p.AddBezier(x + 3.2f * s, y + 19 * s, x + 4 * s, y + 21 * s, x + 6 * s, y + 20.5f * s, x + 6.8f * s, y + 18.6f * s);
        p.AddBezier(x + 6.8f * s, y + 18.6f * s, x + 8 * s, y + 15.5f * s, x + 9.5f * s, y + 13.8f * s, x + 12.6f * s, y + 12.8f * s);
        p.AddBezier(x + 12.6f * s, y + 12.8f * s, x + 14.6f * s, y + 12.1f * s, x + 14.8f * s, y + 9.8f * s, x + 13 * s, y + 8.8f * s);
        p.AddBezier(x + 13 * s, y + 8.8f * s, x + 9 * s, y + 6.4f * s, x + 4.5f * s, y + 3.2f * s, x, y);
        p.CloseFigure(); return p;
    }
    static void Shadow(Graphics g, GraphicsPath path, int spread, int alpha) {
        for (int i = spread; i > 0; i--) using (var pen = new Pen(Color.FromArgb(Math.Max(1, alpha / spread), 0, 0, 0), i * 2) { LineJoin = LineJoin.Round }) {
            var c = (GraphicsPath)path.Clone(); var m = new Matrix(); m.Translate(0, 2); c.Transform(m); g.DrawPath(pen, c); }
    }
    static Color Mix(Color a, Color b, float t) { return Color.FromArgb((int)(a.R + (b.R - a.R) * t), (int)(a.G + (b.G - a.G) * t), (int)(a.B + (b.B - a.B) * t)); }
    /// Size of the drawing (pointer tip at x,y) so a window or bitmap can be made to fit it.
    public static SizeF Measure(Graphics g, string who, string text) {
        using (var f1 = new Font("Segoe UI", 10f, FontStyle.Bold)) using (var f2 = new Font("Segoe UI", 10f))
            return new SizeF(18 + 34 + g.MeasureString(who, f1).Width + g.MeasureString("✓  " + text, f2).Width + 24, 22 + 28 + 14);
    }
    public static void Draw(Graphics g, float x, float y, Color c, string who, string text, bool done) {
        g.SmoothingMode = SmoothingMode.AntiAlias; g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
        var ptr = Pointer(x, y, 1.25f); Shadow(g, ptr, 5, 90);
        using (var br = new LinearGradientBrush(new RectangleF(x, y, 20, 26), Mix(c, Color.White, 0.35f), Mix(c, Color.Black, 0.15f), 60f)) g.FillPath(br, ptr);
        using (var pen = new Pen(Color.FromArgb(240, 255, 255, 255), 1.6f) { LineJoin = LineJoin.Round }) g.DrawPath(pen, ptr);
        using (var f1 = new Font("Segoe UI", 10f, FontStyle.Bold)) using (var f2 = new Font("Segoe UI", 10f)) {
            string t = (done ? "✓  " : "") + text; float w1 = g.MeasureString(who, f1).Width, w2 = g.MeasureString(t, f2).Width;
            var r = new RectangleF(x + 18, y + 22, 14 + 10 + w1 + 6 + w2 + 8, 28); var pill = Pill(r, 14); Shadow(g, pill, 6, 70);
            using (var br = new LinearGradientBrush(r, Color.FromArgb(242, 34, 34, 42), Color.FromArgb(242, 20, 20, 26), 90f)) g.FillPath(br, pill);
            using (var pen = new Pen(Color.FromArgb(110, c), 1.2f)) g.DrawPath(pen, pill);
            using (var br = new SolidBrush(Color.FromArgb(70, c))) g.FillEllipse(br, r.X + 7, r.Y + 6, 16, 16);
            using (var br = new SolidBrush(c)) g.FillEllipse(br, r.X + 10, r.Y + 9, 10, 10);
            using (var br = new SolidBrush(Mix(c, Color.White, 0.3f))) g.DrawString(who, f1, br, r.X + 26, r.Y + 5);
            using (var br = new SolidBrush(Color.FromArgb(done ? 205 : 238, 235, 238, 245))) g.DrawString(t, f2, br, r.X + 26 + w1 + 2, r.Y + 5);
        }
    }
}

class Marker : Form {
    [DllImport("user32.dll")] static extern bool UpdateLayeredWindow(IntPtr h, IntPtr dst, ref PT pos, ref SZ size, IntPtr src, ref PT srcPos, int key, ref BLEND b, int flags);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref PT p);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RC r);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromRect(ref RC r, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr h);
    [DllImport("user32.dll")] static extern int GetAwarenessFromDpiAwarenessContext(IntPtr c);
    [DllImport("user32.dll")] static extern uint GetDpiForSystem();
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RC v, int size);
    struct PT { public int X, Y; } struct SZ { public int W, H; } struct RC { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential, Pack = 1)] struct BLEND { public byte Op, Flags, Alpha, Format; }

    readonly IntPtr target; readonly string state; DateTime stamp = DateTime.MinValue; DateTime changed;
    int px = -1, py = -1; bool frameBase; Color tint = Color.FromArgb(0x7C, 0x5C, 0xFF); string who = "vinput", label = "";
    Bitmap art; bool artDone; string lastKey = ""; bool shown;
    const int SWP = 0x0010 | 0x0002 | 0x0001 | 0x0200 | 0x0400;   // NOACTIVATE | NOMOVE | NOSIZE | NOOWNERZORDER | NOSENDCHANGING

    Marker(IntPtr t, string file) {
        target = t; state = file; Text = "vinput-marker " + t.ToInt64();
        FormBorderStyle = FormBorderStyle.None; ShowInTaskbar = false; StartPosition = FormStartPosition.Manual;
        Location = new Point(-32000, -32000); Size = new Size(1, 1);
        var tm = new Timer { Interval = 33 }; tm.Tick += (s, e) => Tick(); tm.Start();
        Load += (s, e) => Tick();
    }
    protected override bool ShowWithoutActivation { get { return true; } }
    // click-through, layered, tool window (no taskbar / Alt+Tab), never activates. No WS_EX_TOPMOST.
    // The marker is kept directly above the target in the z-order and clipped to its client area by Tick, so it
    // lives only inside the window: windows covering the target cover it too, and it is hidden while the target
    // is minimized, hidden, cloaked or off every monitor; when the user shows the target again it reappears
    // at the last action point.
    protected override CreateParams CreateParams { get { var p = base.CreateParams; p.ExStyle |= 0x20 | 0x80000 | 0x80 | 0x08000000; p.ExStyle &= ~0x8; return p; } }
    protected override void WndProc(ref Message m) { if (m.Msg == 0x21) { m.Result = (IntPtr)3; return; } base.WndProc(ref m); }   // WM_MOUSEACTIVATE -> MA_NOACTIVATE

    [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr h, out uint key, out byte alpha, out uint flags);
    // a window vinput is acting on while it stays minimized for the user ("ghost": layered, alpha 0) shows no marker
    bool Ghost(IntPtr h) { uint k, f; byte a; return (GetWindowLong(h, -20) & 0x80000) != 0 && GetLayeredWindowAttributes(h, out k, out a, out f) && (f & 2) != 0 && a == 0; }
    double Scale(IntPtr h) { try { if (GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(h)) == 0) return GetDpiForSystem() / 96.0; } catch { } return 1.0; }
    bool Load_() {
        try {
            var t = File.GetLastWriteTimeUtc(state); if (t == stamp) return true;
            string[] l = File.ReadAllLines(state); if (l.Length < 5) return true;
            px = int.Parse(l[0]); py = int.Parse(l[1]);
            try { tint = ColorTranslator.FromHtml(l[2]); } catch { }
            who = l[3]; label = l[4]; frameBase = l.Length > 5 && l[5].Trim() == "frame";
            stamp = t; changed = DateTime.UtcNow; return true;
        } catch (FileNotFoundException) { return false; } catch (DirectoryNotFoundException) { return false; } catch { return true; }
    }
    void Hide_() { if (!shown) return; Push(null, 0, 0, 0, 0, 0, 0, 0); shown = false; lastKey = ""; }
    void Tick() {
        if (!IsWindow(target) || !File.Exists(state) || !Load_()) { Close(); return; }
        int cloaked = 0; DwmGetWindowAttribute(target, 14, out cloaked, 4);
        if (IsIconic(target) || !IsWindowVisible(target) || cloaked != 0 || Ghost(target) || px < 0 || py < 0) { Hide_(); return; }
        PT o = new PT(); ClientToScreen(target, ref o); RC c; GetClientRect(target, out c); double f = Scale(target);
        int cx = o.X, cy = o.Y, cw = (int)Math.Round(c.R * f), ch = (int)Math.Round(c.B * f);
        int x = px, y = py;
        if (frameBase) { RC fr; if (DwmGetWindowAttribute(target, 9, out fr, 16) == 0) { x = fr.L + px - cx; y = fr.T + py - cy; } }
        if (x < 0 || y < 0 || x >= cw || y >= ch) { Hide_(); return; }
        var client = new RC { L = cx, T = cy, R = cx + cw, B = cy + ch };
        if (MonitorFromRect(ref client, 0) == IntPtr.Zero) { Hide_(); return; }   // off every monitor (a ghost restore)
        bool done = (DateTime.UtcNow - changed).TotalMilliseconds > 900;
        if (art == null || artDone != done || lastKey == "") {
            if (art != null) art.Dispose();
            SizeF sz; using (var tmp = new Bitmap(1, 1)) using (var g0 = Graphics.FromImage(tmp)) sz = AiCursorArt.Measure(g0, who, label);
            art = new Bitmap((int)sz.Width + 16, (int)sz.Height + 8, PixelFormat.Format32bppArgb);
            using (var g = Graphics.FromImage(art)) { g.Clear(Color.Transparent); AiCursorArt.Draw(g, 6, 4, tint, who, done ? "done: " + label : label + "…", done); }
            artDone = done; lastKey = "";
        }
        // the art's pointer tip sits at (6,4); clip the art to the client rectangle so the marker lives only
        // inside the window, and keep the window directly above the target (never topmost) so covering windows
        // cover the marker too
        int ax = cx + x - 6, ay = cy + y - 4;
        int l = Math.Max(ax, cx), t = Math.Max(ay, cy), r = Math.Min(ax + art.Width, cx + cw), b = Math.Min(ay + art.Height, cy + ch);
        if (r <= l || b <= t) { Hide_(); return; }
        string key = l + "," + t + "," + r + "," + b + "," + ax + "," + ay + "," + artDone + "," + stamp.Ticks;
        if (key != lastKey) { Push(art, l, t, r - l, b - t, l - ax, t - ay, 255); lastKey = key; shown = true; }
        IntPtr above = GetWindow(target, 3);   // GW_HWNDPREV
        if (above != Handle) {
            IntPtr after = (above == IntPtr.Zero || (GetWindowLong(above, -20) & 0x8) != 0) ? IntPtr.Zero : above;   // HWND_TOP of the normal band
            SetWindowPos(Handle, after, 0, 0, 0, 0, SWP);
        }
        if ((GetWindowLong(Handle, -20) & 0x8) != 0) SetWindowPos(Handle, (IntPtr)(-2), 0, 0, 0, 0, SWP);   // HWND_NOTOPMOST, should never be needed
    }
    void Push(Bitmap b, int x, int y, int w, int h, int sx, int sy, int alpha) {
        Bitmap src = b ?? new Bitmap(1, 1, PixelFormat.Format32bppArgb); if (b == null) { w = 1; h = 1; x = -32000; y = -32000; }
        IntPtr screen = GetDC(IntPtr.Zero), mem = CreateCompatibleDC(screen), hb = src.GetHbitmap(Color.FromArgb(0)), old = SelectObject(mem, hb);
        var pos = new PT { X = x, Y = y }; var size = new SZ { W = w, H = h }; var sp = new PT { X = sx, Y = sy };
        var bl = new BLEND { Op = 0, Flags = 0, Alpha = (byte)alpha, Format = 1 };
        UpdateLayeredWindow(Handle, screen, ref pos, ref size, mem, ref sp, 0, ref bl, 2);
        SelectObject(mem, old); DeleteObject(hb); DeleteDC(mem); ReleaseDC(IntPtr.Zero, screen); if (b == null) src.Dispose();
    }
    [STAThread] static void Main(string[] a) {
        try { SetProcessDpiAwarenessContext((IntPtr)(-4)); } catch { }
        int ti = Array.IndexOf(a, "--target"), si = Array.IndexOf(a, "--state");
        if (ti < 0 || si < 0 || ti + 1 >= a.Length || si + 1 >= a.Length) return;   // no target: draw nothing (never a desktop marker)
        bool first; using (var one = new System.Threading.Mutex(true, "vinput-marker-" + a[ti + 1], out first)) {
            if (!first) return;                                     // that window already has its marker (it re-reads the state file)
            try { Application.Run(new Marker((IntPtr)long.Parse(a[ti + 1]), a[si + 1])); }
            catch (Exception ex) { try { File.AppendAllText(a[si + 1] + ".err", DateTime.UtcNow.ToString("o") + " " + ex + "\n"); } catch { } }
        }
    }
}
