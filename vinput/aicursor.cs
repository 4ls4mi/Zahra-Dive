// aicursor: the AI's marker in Zahra's cursor design (a rounded navy pointer with a white rim and the AI's colour dot,
// beside Zahra's dark glass status pill with the AI's name and what it is doing, then "done"), drawn ONLY INSIDE the window the AI
// controls - never on the desktop. It animates like Zahra's cursor: it glides to each new point on a slight arc,
// leaning into the move (a twirl on long trips) with a fine glowing trail, ripples on a click, squeezes and pulls a
// selection box on a drag, bounces dots while typing and runs chevrons while scrolling; at rest it is a still picture.
// One marker process per target window. Its window is layered, click-through, never activates and is NOT topmost:
// it is kept directly above the target in the z-order (so any window covering the target covers it too), clipped to
// the target's client area by Tick, follows it when moved or resized, and is hidden while the target is minimized,
// hidden, cloaked or off every monitor; when the user shows the target again it reappears at the last action point
// (an action that happened while it was hidden is not replayed).
// No SetCursorPos / SendInput / mouse_event / ShowCursor / SetForegroundWindow / HWND_TOPMOST here.
// Usage: aicursor --target <hwnd> --state <file>
//   state file lines: x, y, #RRGGBB, agent, label, client|frame, stamp[, from-x, from-y (a drag's start)]. The marker
//   exits when the file is deleted (vinput marker off) or the target window is gone. Without --target nothing is drawn.
using System; using System.Collections.Generic; using System.Diagnostics; using System.Drawing; using System.Drawing.Drawing2D;
using System.Drawing.Imaging; using System.Drawing.Text; using System.Runtime.InteropServices; using System.Windows.Forms; using System.IO;

public static class AiCursorArt {
    public static GraphicsPath Pill(RectangleF r, float rad) { var p = new GraphicsPath(); float d = rad * 2; p.AddArc(r.X, r.Y, d, d, 180, 90); p.AddArc(r.Right - d, r.Y, d, d, 270, 90); p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90); p.AddArc(r.X, r.Bottom - d, d, d, 90, 90); p.CloseFigure(); return p; }
    /// Zahra's pointer, tip at (0,0), about 24 units tall: a rounded, tail-less arrow with soft corners.
    public static GraphicsPath Arrow() {
        float[][] pts = { new[] { 0f, 0f, 1.2f }, new[] { -0.3f, 20.6f, 2.6f }, new[] { 8.8f, 23.2f, 2.6f }, new[] { 16.4f, 12.8f, 2.4f } };
        var p = new GraphicsPath(); int n = pts.Length;
        for (int i = 0; i < n; i++) {
            float[] a = pts[(i + n - 1) % n], c = pts[i], b = pts[(i + 1) % n]; float r = c[2];
            Func<float[], PointF> towards = q => { float dx = q[0] - c[0], dy = q[1] - c[1], l = Math.Max(0.001f, (float)Math.Sqrt(dx * dx + dy * dy)); return new PointF(c[0] + dx / l * r, c[1] + dy / l * r); };
            PointF i0 = towards(a), o0 = towards(b), cc = new PointF(c[0], c[1]);
            p.AddBezier(i0, new PointF(i0.X + (cc.X - i0.X) * 2 / 3, i0.Y + (cc.Y - i0.Y) * 2 / 3), new PointF(o0.X + (cc.X - o0.X) * 2 / 3, o0.Y + (cc.Y - o0.Y) * 2 / 3), o0);
        }
        p.CloseFigure(); return p;
    }
    public static Color A(int a, int r, int g, int b) { return Color.FromArgb(Math.Max(0, Math.Min(255, a)), r, g, b); }
    public static Color A(double a, Color c) { return Color.FromArgb(Math.Max(0, Math.Min(255, (int)(a * 255))), c.R, c.G, c.B); }
    public static void Disc(Graphics g, float x, float y, float r, Color c) { using (var b = new SolidBrush(c)) g.FillEllipse(b, x - r, y - r, 2 * r, 2 * r); }
    /// The pointer with its tip at (x,y): lean+spin in radians, squash 1 = at rest, d = DPI scale.
    public static void Pointer(Graphics g, float x, float y, float turn, float squash, float d, Color tint, bool working, double time) {
        float k = 1.05f * d, deg = (float)(turn * 180 / Math.PI) - 6f, sx = k * Math.Min(2 - squash, 1.2f), sy = k * squash;
        using (var path = Arrow()) {
            var st = g.Save();
            g.TranslateTransform(x + 1.2f * d, y + 2.2f * d); g.RotateTransform(deg); g.ScaleTransform(sx, sy);
            foreach (var wa in new[] { new[] { 11f, 0.05f }, new[] { 8.4f, 0.09f }, new[] { 6.4f, 0.15f } })
                using (var pen = new Pen(A(wa[1], Color.Black), wa[0]) { LineJoin = LineJoin.Round }) g.DrawPath(pen, path);
            g.Restore(st); st = g.Save();
            g.TranslateTransform(x, y); g.RotateTransform(deg); g.ScaleTransform(sx, sy);
            using (var pen = new Pen(Color.White, 5.4f) { LineJoin = LineJoin.Round }) g.DrawPath(pen, path);
            using (var br = new SolidBrush(Color.White)) g.FillPath(br, path);
            using (var br = new LinearGradientBrush(new PointF(0, 0), new PointF(10, 24), Color.FromArgb(36, 54, 88), Color.FromArgb(8, 14, 30))) {
                br.InterpolationColors = new ColorBlend { Colors = new[] { Color.FromArgb(36, 54, 88), Color.FromArgb(15, 28, 52), Color.FromArgb(8, 14, 30) }, Positions = new[] { 0f, 0.55f, 1f } };
                g.FillPath(br, path);
            }
            using (var pen = new Pen(A(0.35, Color.FromArgb(160, 200, 255)), 1.1f) { StartCap = LineCap.Round, EndCap = LineCap.Round }) g.DrawLine(pen, 1.3f, 4f, 1.1f, 16f);
            // the mark that tells it from your pointer: the AI's colour dot on the body
            Disc(g, 8.6f, 15.4f, 4.6f / 1.05f, A(0.22, Color.FromArgb(120, 200, 255)));
            Disc(g, 8.6f, 15.4f, 2.6f / 1.05f, tint);
            using (var pen = new Pen(A(0.9, Color.FromArgb(220, 245, 255)), 0.85f)) g.DrawEllipse(pen, 8.6f - 2.6f / 1.05f, 15.4f - 2.6f / 1.05f, 5.2f / 1.05f, 5.2f / 1.05f);
            g.Restore(st);
        }
        if (working) {   // a small spark circling the tip while it works
            double ang = time * 7; float px = x + (float)Math.Cos(ang) * 7 * d, py = y + (float)Math.Sin(ang) * 7 * d;
            Disc(g, px, py, 3.2f * d, A(0.25, Color.FromArgb(120, 220, 255))); Disc(g, px, py, 1.4f * d, Color.FromArgb(235, 250, 255));
        }
    }
    static readonly Dictionary<float, Font[]> fonts = new Dictionary<float, Font[]>();
    static Font[] Fonts(float d) { Font[] f; if (!fonts.TryGetValue(d, out f)) { f = new[] { new Font("Segoe UI", 13.5f * d, FontStyle.Bold, GraphicsUnit.Pixel), new Font("Segoe UI", 12.5f * d, GraphicsUnit.Pixel) }; fonts[d] = f; } return f; }
    /// Zahra's action pill (the one under her bubble, bubble.rs action_label): an "air pillow" capsule with an
    /// aurora rim (purple, cyan, pink) and a violet glow, a dark purple body blown full of air (a puff in the middle,
    /// shade underneath, a glossy top), a stitched seam just inside the edge, and bold white words with a dark
    /// outline. Where it goes (under the pointer, tip at x,y) and how big it is:
    public static RectangleF PillRect(Graphics g, float x, float y, float d, string who, string text) {
        float w = g.MeasureString(PillText(who, "✓  " + text), Fonts(d)[0]).Width;
        return new RectangleF(x + 17 * d, y + 25 * d, Math.Min(346 * d, w + 36 * d), 40 * d);
    }
    static string PillText(string who, string text) { return who + "  \u00B7  " + text; }
    static GraphicsPath Capsule(RectangleF r) { return Pill(r, Math.Min(r.Height, r.Width) / 2); }
    static void Fill(Graphics g, RectangleF r, Color top, Color bottom) {
        if (r.Width <= 1 || r.Height <= 1) return;
        using (var path = Capsule(r)) using (var br = new LinearGradientBrush(new RectangleF(r.X, r.Y - 0.5f, r.Width, r.Height + 1), top, bottom, 90f)) g.FillPath(br, path);
    }
    public static void PillDraw(Graphics g, float x, float y, float d, Color c, string who, string text, bool done) {
        var r = PillRect(g, x, y, d, who, text);
        string t = PillText(who, (done ? "✓  " : "") + text);
        // glow and drop shadow
        foreach (var gl in new[] { new { grow = 8f, a = 14 }, new { grow = 5f, a = 26 }, new { grow = 2.5f, a = 44 } }) {
            var e = RectangleF.Inflate(r, gl.grow * d, gl.grow * d);
            using (var path = Capsule(e)) using (var br = new SolidBrush(A(gl.a, 0x8B, 0x5C, 0xF6))) g.FillPath(br, path);
        }
        using (var path = Capsule(new RectangleF(r.X, r.Y + 5 * d, r.Width, r.Height))) using (var br = new SolidBrush(A(110, 0, 0, 0))) g.FillPath(br, path);
        // the rim: a capsule of aurora colour, the body inset inside it
        using (var path = Capsule(r))
        using (var br = new LinearGradientBrush(new RectangleF(r.X - 1, r.Y, r.Width + 2, r.Height), Color.Black, Color.Black, 0f)) {
            br.InterpolationColors = new ColorBlend { Colors = new[] { Color.FromArgb(0x8B, 0x5C, 0xF6), Color.FromArgb(0x22, 0xD3, 0xEE), Color.FromArgb(0xF4, 0x72, 0xB6) }, Positions = new[] { 0f, 0.5f, 1f } };
            g.FillPath(br, path);
        }
        var body = RectangleF.Inflate(r, -2 * d, -2 * d);
        Fill(g, body, Color.FromArgb(0x3B, 0x2A, 0x63), Color.FromArgb(0x08, 0x06, 0x10));
        // puff: lighter in the middle, darker toward the ends
        Fill(g, RectangleF.FromLTRB(body.Left + body.Width * 0.18f, body.Top + 2 * d, body.Right - body.Width * 0.18f, body.Bottom - 3 * d), A(70, 0x2A, 0x20, 0x4A), A(0, 0x2A, 0x20, 0x4A));
        // shade underneath, like air pushing the bottom out
        Fill(g, RectangleF.FromLTRB(body.Left + 4 * d, body.Top + body.Height / 2, body.Right - 4 * d, body.Bottom - 1 * d), A(0, 0, 0, 0), A(120, 0, 0, 0));
        // the glossy top
        Fill(g, RectangleF.FromLTRB(body.Left + 12 * d, body.Top + 2 * d, body.Right - 12 * d, body.Top + body.Height * 0.46f), A(95, 255, 255, 255), A(0, 255, 255, 255));
        // the stitched seam of an air pillow
        using (var path = Capsule(RectangleF.Inflate(body, -4.5f * d, -4.5f * d)))
        using (var pen = new Pen(A(60, 255, 255, 255), 1f * d) { DashPattern = new[] { 4f, 3f } }) g.DrawPath(pen, path);
        // the words: a shadow, a dark outline all round, then white (bold, like hers)
        var f = Fonts(d)[0]; var clip = g.Clip; g.SetClip(RectangleF.FromLTRB(r.Left, r.Top, r.Right - 14 * d, r.Bottom));
        float tx = r.X + 18 * d, ty = r.Y + (r.Height - f.GetHeight(g)) / 2;
        using (var sh = new SolidBrush(A(150, 0, 0, 0))) g.DrawString(t, f, sh, tx, ty + 2 * d);
        using (var ol = new SolidBrush(Color.FromArgb(8, 6, 14)))
            foreach (var o in new[] { new PointF(-1, 0), new PointF(1, 0), new PointF(0, -1), new PointF(0, 1), new PointF(-0.7f, -0.7f), new PointF(0.7f, -0.7f), new PointF(-0.7f, 0.7f), new PointF(0.7f, 0.7f) })
                g.DrawString(t, f, ol, tx + o.X * d, ty + o.Y * d);
        using (var ink = new SolidBrush(A(done ? 225 : 255, 0xF6, 0xF6, 0xFA))) g.DrawString(t, f, ink, tx, ty);
        g.Clip = clip;
    }
    public static Color Mix(Color a, Color b, float t) { return Color.FromArgb((int)(a.R + (b.R - a.R) * t), (int)(a.G + (b.G - a.G) * t), (int)(a.B + (b.B - a.B) * t)); }
    public static float Ease(double t) { t = Math.Max(0, Math.Min(1, t)); return (float)(t < 0.5 ? 4 * t * t * t : 1 - Math.Pow(-2 * t + 2, 3) / 2); }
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

    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    readonly IntPtr target; readonly string state; DateTime stamp = DateTime.MinValue;
    int px = -1, py = -1, fx = -1, fy = -1; bool frameBase; Color tint = Color.FromArgb(0x96, 0x78, 0xFF); string who = "Zahra", label = "";   // Zahra's cursor violet
    Bitmap art; bool artDone; string lastKey = ""; bool shown, fresh;
    const int SWP = 0x0010 | 0x0002 | 0x0001 | 0x0200 | 0x0400;   // NOACTIVATE | NOMOVE | NOSIZE | NOOWNERZORDER | NOSENDCHANGING

    // ---- motion (client coordinates of the target, physical pixels), like Zahra's cursor ----
    readonly Timer tm;   // 33 ms at rest, 16 ms while it moves
    readonly Stopwatch clock = Stopwatch.StartNew(); double Now { get { return clock.Elapsed.TotalSeconds; } }
    bool hasPos; float curX, curY, lean, spin, squash = 1, velX, velY; double lastFrame, idleSince;
    bool flying; float fromX, fromY, toX, toY, bend; bool twirl; double flyStart, flySecs; int turns;
    string act; double actStart, actLen; int clicks; bool right, down;
    class Step { public bool Move; public float X, Y; public string Act; }
    readonly Queue<Step> queue = new Queue<Step>();
    class Ripple { public float X, Y; public double Born; public bool Right; public int Ring; }
    readonly List<Ripple> ripples = new List<Ripple>();
    bool selecting; float selX, selY, selEndX, selEndY; double selUntil;
    readonly List<float[]> trail = new List<float[]>();   // x, y, time

    Marker(IntPtr t, string file) {
        target = t; state = file; Text = "vinput-marker " + t.ToInt64();
        FormBorderStyle = FormBorderStyle.None; ShowInTaskbar = false; StartPosition = FormStartPosition.Manual;
        Location = new Point(-32000, -32000); Size = new Size(1, 1);
        tm = new Timer { Interval = 33 }; tm.Tick += (s, e) => Tick(); tm.Start();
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
            fx = -1; fy = -1; if (l.Length > 8) { int a, b; if (int.TryParse(l[7], out a) && int.TryParse(l[8], out b)) { fx = a; fy = b; } }
            stamp = t; fresh = true; return true;
        } catch (FileNotFoundException) { return false; } catch (DirectoryNotFoundException) { return false; } catch { return true; }
    }
    void Hide_() { if (!shown) return; Push(null, 0, 0, 0, 0, 0, 0, 0); shown = false; lastKey = ""; }

    // a new action seen while the marker is on screen: glide there, then show what it does
    void Plan(int x, int y, int sx, int sy) {
        queue.Clear(); string a = label.ToLowerInvariant();
        string kind = a.StartsWith("scroll") ? "scroll" : a == "type" || a == "set value" ? "type" : a == "drag" ? "drag" : a == "hover" || a == "move" ? "" : "click";
        right = a == "rclick"; clicks = a == "dblclick" ? 2 : 1; down = !a.Contains("up");
        if (kind == "drag" && sx >= 0) { queue.Enqueue(new Step { Move = true, X = sx, Y = sy }); queue.Enqueue(new Step { Act = "drag", X = x, Y = y }); }
        else { queue.Enqueue(new Step { Move = true, X = x, Y = y }); if (kind != "") queue.Enqueue(new Step { Act = kind }); }
    }
    void Fly(float x, float y, double secs, float b, bool tw) { fromX = curX; fromY = curY; toX = x; toY = y; flyStart = Now; flySecs = secs; bend = b; twirl = tw; flying = true; }
    bool Animating(double now) {
        return flying || act != null || queue.Count > 0 || ripples.Count > 0 || (selecting && now < selUntil);
    }
    void Step_(double now, float d) {
        float dt = (float)Math.Max(1e-3, Math.Min(0.1, now - lastFrame)); lastFrame = now;
        float bx = curX, by = curY;
        if (!flying && act == null && queue.Count > 0) {
            var st = queue.Dequeue();
            if (st.Move) {
                float dist = (float)Math.Sqrt((st.X - curX) * (st.X - curX) + (st.Y - curY) * (st.Y - curY));
                if (dist < 1) { curX = st.X; curY = st.Y; }
                else { turns++; Fly(st.X, st.Y, 0.22 + Math.Min(dist / (2600.0 * d), 0.45), turns % 2 == 0 ? 0.16f : -0.16f, dist > 260 * d); }
            } else if (st.Act == "drag") {
                // squeeze to press, then pull the selection box to the end point
                squash = 0.84f; selecting = true; selX = curX; selY = curY; selEndX = st.X; selEndY = st.Y;
                float dist = (float)Math.Sqrt((st.X - curX) * (st.X - curX) + (st.Y - curY) * (st.Y - curY));
                double secs = 0.3 + Math.Min(dist / (1800.0 * d), 0.6); Fly(st.X, st.Y, secs, 0, false); selUntil = now + secs + 0.5;
            } else { act = st.Act; actStart = now; actLen = act == "click" ? 0.22 + 0.12 * clicks : act == "type" ? 0.9 : 0.8; }
        }
        if (flying) {
            double t = Math.Min(1, (now - flyStart) / flySecs); float e = AiCursorArt.Ease(t);
            float dx = toX - fromX, dy = toY - fromY, len = Math.Max(1, (float)Math.Sqrt(dx * dx + dy * dy)), lift = (float)Math.Sin(Math.PI * e) * len * bend;
            curX = fromX + dx * e + (-dy / len) * lift; curY = fromY + dy * e + (dx / len) * lift;
            spin = twirl ? (float)(2 * Math.PI) * AiCursorArt.Ease((t - 0.15) / 0.7) : 0;
            if (t >= 1) { flying = false; spin = 0; curX = toX; curY = toY; }
        }
        if (act != null) {
            double t = now - actStart;
            if (act == "click") {
                int n = (int)(t / 0.12), have = 0; foreach (var r in ripples) if (r.Born >= actStart) have++;
                if (have < Math.Min(n + 1, clicks)) ripples.Add(new Ripple { X = curX, Y = curY, Born = now, Right = right, Ring = have });
                squash = 1 - 0.18f * (float)Math.Max(0, 1 - (t % 0.12) / 0.12);
            }
            if (t >= actLen) { act = null; squash = 1; }
        } else if (!flying || !selecting) squash += (1 - squash) * Math.Min(1, dt * 12);
        float vx = (curX - bx) / dt, vy = (curY - by) / dt; velX += (vx - velX) * 0.35f; velY += (vy - velY) * 0.35f;
        float want = Math.Max(-0.45f, Math.Min(0.45f, velX / (1800 * d))); lean += (want - lean) * Math.Min(1, dt * 10);
        if (Math.Abs(curX - bx) + Math.Abs(curY - by) > 0.5f) trail.Add(new[] { curX, curY, (float)now });
        trail.RemoveAll(q => now - q[2] > 0.32); ripples.RemoveAll(r => now - r.Born > 0.45);
        if (selecting && now >= selUntil) selecting = false;
    }

    void Tick() {
        if (!IsWindow(target) || !File.Exists(state) || !Load_()) { Close(); return; }
        int cloaked = 0; DwmGetWindowAttribute(target, 14, out cloaked, 4);
        bool hidden = IsIconic(target) || !IsWindowVisible(target) || cloaked != 0 || Ghost(target) || px < 0 || py < 0;
        PT o = new PT(); ClientToScreen(target, ref o); RC c; GetClientRect(target, out c); double f = Scale(target);
        int cx = o.X, cy = o.Y, cw = (int)Math.Round(c.R * f), ch = (int)Math.Round(c.B * f);
        int x = px, y = py, sx = fx, sy = fy;
        if (frameBase) { RC fr; if (DwmGetWindowAttribute(target, 9, out fr, 16) == 0) { x = fr.L + px - cx; y = fr.T + py - cy; if (sx >= 0) { sx = fr.L + fx - cx; sy = fr.T + fy - cy; } } }
        float d = Math.Max(1f, GetDpiForWindow(Handle) / 96f);
        double now = Now;
        if (fresh) {
            fresh = false;
            if (hidden || !shown || !hasPos) {   // first sight, or it happened while the window was hidden: just be there
                queue.Clear(); flying = false; act = null; ripples.Clear(); selecting = false; trail.Clear();
                curX = x; curY = y; hasPos = true;
                if (!hidden && !shown) Plan(x, y, -1, -1);   // first appearance: still show the click / typing / scrolling
            } else Plan(x, y, sx, sy);
            idleSince = now; lastFrame = now;
        }
        if (hidden) { Hide_(); return; }
        bool moving = Animating(now);
        if (moving) Step_(now, d); else { curX = x; curY = y; lean = 0; spin = 0; squash = 1; trail.Clear(); velX = velY = 0; lastFrame = now; }
        if (moving && !Animating(now)) idleSince = now;
        if (x < 0 || y < 0 || x >= cw || y >= ch) { Hide_(); return; }
        var client = new RC { L = cx, T = cy, R = cx + cw, B = cy + ch };
        if (MonitorFromRect(ref client, 0) == IntPtr.Zero) { Hide_(); return; }   // off every monitor (a ghost restore)
        tm.Interval = Animating(now) ? 16 : 33;
        if (Animating(now)) DrawMoving(cx, cy, cw, ch, d, now);
        else DrawStill(cx, cy, cw, ch, x, y, d, now);
        IntPtr above = GetWindow(target, 3);   // GW_HWNDPREV
        if (above != Handle) {
            IntPtr after = (above == IntPtr.Zero || (GetWindowLong(above, -20) & 0x8) != 0) ? IntPtr.Zero : above;   // HWND_TOP of the normal band
            SetWindowPos(Handle, after, 0, 0, 0, 0, SWP);
        }
        if ((GetWindowLong(Handle, -20) & 0x8) != 0) SetWindowPos(Handle, (IntPtr)(-2), 0, 0, 0, 0, SWP);   // HWND_NOTOPMOST, should never be needed
    }
    string Text_(bool done) { return done ? "done: " + label : label + "…"; }

    // at rest: one still picture, pointer tip 6,4 px inside the marker window, redrawn only when something changes
    void DrawStill(int cx, int cy, int cw, int ch, int x, int y, float d, double now) {
        bool done = now - idleSince > 0.9;
        if (art == null || artDone != done || lastKey == "") {
            if (art != null) art.Dispose();
            RectangleF pr; using (var tmp = new Bitmap(1, 1)) using (var g0 = Graphics.FromImage(tmp)) pr = AiCursorArt.PillRect(g0, 6, 4, d, who, Text_(true));
            art = new Bitmap((int)Math.Ceiling(pr.Right + 12 * d), (int)Math.Ceiling(pr.Bottom + 16 * d), PixelFormat.Format32bppArgb);
            using (var g = Graphics.FromImage(art)) {
                g.Clear(Color.Transparent); g.SmoothingMode = SmoothingMode.AntiAlias; g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
                AiCursorArt.PillDraw(g, 6, 4, d, tint, who, Text_(done), done);
                AiCursorArt.Pointer(g, 6, 4, 0, 1, d, tint, false, now);
            }
            artDone = done; lastKey = "";
        }
        // clip the art to the client rectangle so the marker lives only inside the window
        int ax = cx + x - 6, ay = cy + y - 4;
        int l = Math.Max(ax, cx), t = Math.Max(ay, cy), r = Math.Min(ax + art.Width, cx + cw), b = Math.Min(ay + art.Height, cy + ch);
        if (r <= l || b <= t) { Hide_(); return; }
        string key = l + "," + t + "," + r + "," + b + "," + ax + "," + ay + "," + artDone + "," + stamp.Ticks;
        if (key != lastKey) { Push(art, l, t, r - l, b - t, l - ax, t - ay, 255); lastKey = key; shown = true; }
    }

    // moving: a frame covering everything that moves (pointer, trail, ripples, selection, pill), clipped to the client area
    void DrawMoving(int cx, int cy, int cw, int ch, float d, double now) {
        RectangleF pr; using (var tmp = new Bitmap(1, 1)) using (var g0 = Graphics.FromImage(tmp)) pr = AiCursorArt.PillRect(g0, curX, curY, d, who, Text_(false));
        float pad = 64 * d, minX = curX - pad, minY = curY - pad, maxX = Math.Max(curX + pad, pr.Right + 70 * d), maxY = Math.Max(curY + pad, pr.Bottom + 16 * d);
        Action<float, float> inc = (a, b) => { minX = Math.Min(minX, a - pad); minY = Math.Min(minY, b - pad); maxX = Math.Max(maxX, a + pad); maxY = Math.Max(maxY, b + pad); };
        foreach (var q in trail) inc(q[0], q[1]);
        foreach (var r in ripples) inc(r.X, r.Y);
        if (selecting) { inc(selX, selY); inc(selEndX, selEndY); }
        int l = Math.Max(cx, cx + (int)Math.Floor(minX)), t = Math.Max(cy, cy + (int)Math.Floor(minY));
        int rr = Math.Min(cx + cw, cx + (int)Math.Ceiling(maxX)), bb = Math.Min(cy + ch, cy + (int)Math.Ceiling(maxY));
        if (rr <= l || bb <= t) { Hide_(); return; }
        using (var bmp = new Bitmap(rr - l, bb - t, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                g.Clear(Color.Transparent); g.SmoothingMode = SmoothingMode.AntiAlias; g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
                g.TranslateTransform(cx - l, cy - t);   // draw in client coordinates
                Paint_(g, d, now, pr);
            }
            Push(bmp, l, t, rr - l, bb - t, 0, 0, 255);
        }
        shown = true; lastKey = "";
    }

    void Paint_(Graphics g, float d, double now, RectangleF pr) {
        // the selection box being pulled (a drag)
        if (selecting) {
            float ex = flying ? curX : selEndX, ey = flying ? curY : selEndY;
            double fade = flying ? 1 : Math.Max(0, (selUntil - now) / 0.5);
            var r = RectangleF.FromLTRB(Math.Min(selX, ex), Math.Min(selY, ey), Math.Max(selX, ex), Math.Max(selY, ey));
            using (var br = new SolidBrush(AiCursorArt.A(0.16 * fade, Color.FromArgb(139, 92, 246)))) g.FillRectangle(br, r);
            using (var pen = new Pen(AiCursorArt.A(0.9 * fade, Color.FromArgb(180, 150, 255)), 1.6f * d) { DashPattern = new[] { 4.4f, 3.1f }, DashOffset = -(float)(now * 25) }) g.DrawRectangle(pen, r.X, r.Y, r.Width, r.Height);
        }
        // click ripples (cyan, amber for a right click)
        foreach (var rp in ripples) {
            double t = Math.Min(1, (now - rp.Born) / 0.45), life = 1 - t;
            Color col = rp.Right ? Color.FromArgb(255, 186, 92) : Color.FromArgb(94, 231, 255);
            float rad = (6 + 34 * AiCursorArt.Ease(t)) * d * (1 + 0.25f * rp.Ring);
            AiCursorArt.Disc(g, rp.X, rp.Y, rad, AiCursorArt.A(0.10 * life, col));
            using (var pen = new Pen(AiCursorArt.A(0.85 * life, col), (float)(2.2 * d * life + 0.6))) g.DrawEllipse(pen, rp.X - rad, rp.Y - rad, 2 * rad, 2 * rad);
        }
        // a fine glowing trail behind the move
        for (int i = 1; i < trail.Count; i++) {
            float[] p = trail[i - 1], q = trail[i]; double age = Math.Min(1, (now - p[2]) / 0.32);
            float k = (float)((1 - age) * (0.35 + 0.65 * i / trail.Count));
            using (var pen = new Pen(AiCursorArt.A(0.5 * k, Color.FromArgb(130 + (int)(110 * k), 200, 255)), 1.6f * d * (0.4f + 0.6f * k)) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                g.DrawLine(pen, p[0], p[1], q[0], q[1]);
        }
        AiCursorArt.PillDraw(g, curX, curY, d, tint, who, Text_(false), false);
        AiCursorArt.Pointer(g, curX, curY, lean + spin, squash, d, tint, true, now);
        // what it is doing, just past the pill: hopping dots and a caret (typing) or running chevrons (scrolling)
        float ix = pr.Right + 16 * d, iy = pr.Y + pr.Height / 2; double ta = now - actStart;
        if (act == "type") {
            for (int i = 0; i < 3; i++) { float hop = (float)Math.Max(0, Math.Sin(ta * 9 - i * 0.9)) * 5 * d; AiCursorArt.Disc(g, ix + i * 9 * d, iy - hop, 2.8f * d, Color.FromArgb(94, 231, 255)); }
            if ((int)(ta * 3) % 2 == 0) using (var br = new SolidBrush(AiCursorArt.A(0.9, Color.White))) g.FillRectangle(br, ix + 28 * d, iy - 8 * d, 2.2f * d, 15 * d);
        } else if (act == "scroll") {
            for (int i = 0; i < 3; i++) {
                double ph = (ta * 2.2 + i / 3.0) % 1.0; float dir = down ? 1 : -1, yy = iy + dir * (float)(ph - 0.5) * 26 * d;
                using (var pen = new Pen(AiCursorArt.A(1 - Math.Abs(ph - 0.5) * 2, Color.FromArgb(94, 231, 255)), 2.6f * d) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
                    g.DrawLines(pen, new[] { new PointF(ix + 2 * d, yy - dir * 5 * d), new PointF(ix + 10 * d, yy + dir * 3 * d), new PointF(ix + 18 * d, yy - dir * 5 * d) });
            }
        }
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
