// ocrpanel.exe - reads the text in one picture FILE with Windows' own text recognition
// (Windows.Media.Ocr), for Tarkov Minimap: when a screenshot the game saved happens to show the
// game's exit list ("EXFIL01 <name>" ...), the minimap learns the exit numbers from it.
//
// It only reads the file it is given. It never captures the screen, never looks at another
// program's memory or window, sends no input and opens no network connection. It lowers its own
// priority to "below normal" before it does anything, because it runs while the game is running.
//
//   ocrpanel.exe <picture> [options]     one picture, one line of JSON on stdout, then it ends
//   ocrpanel.exe --serve [options]       stays: every line on stdin is "<picture>[<TAB>option...]",
//                                        every answer one line of JSON; closing stdin ends it
//   ocrpanel.exe --langs                 the recognition languages installed on this PC
//
//   --crop=l,t,r,b   the part of the picture to read, as fractions of its width and height
//                    (default 0.5,0,1,0.62: the right half, the top 62 % - the list is top right)
//   --scale=auto|N   enlarge the part before reading (auto: so that the picture would be about
//                    3600 px high - small text is read much better enlarged; 1 = as it is)
//   --prep=max|luma|none|inv   max (default): grey from the brightest colour channel, so the red rows are as
//                    bright as the white ones;  luma: ordinary grey;  none: the colours as they
//                    are;  inv: as max, dark text on light
//   --lang=<tag>     recognition language (default: English if installed, else the first of the
//                    user's languages that has one)
//   --words          also give every word with its box
//
//   stdout: { "ok":true, "lines":[{ "text":"..", "x":0, "y":0, "w":0, "h":0 }], "lang":"en-US",
//             "ms":0, "cpu":0, "w":3840, "h":2160, "crop":[x,y,w,h], "scale":1, "t":[load,prep,ocr] }
//           x, y, w, h are in pixels of the whole picture.  cpu = processor time used so far (ms).
//           { "ok":false, "error":"..." } when it could not be read; "no-ocr-language" when Windows
//           has no recognition language installed.
//
// Build (the app does this itself, see src\exitpanel.js ensureHelper):
//   csc -nologo -optimize+ -platform:anycpu -out:bin\ocrpanel.exe -r:System.Runtime.dll
//       -r:%WINDIR%\System32\WinMetadata\Windows.Foundation.winmd  (+ Windows.Graphics, .Media,
//       .Storage, .Globalization)  native\ocrpanel.cs
// Only what every Windows 10/11 has is referenced (no Windows SDK): that is why the Windows
// operations are waited for by hand (Wait) and not with await.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Threading;
using Windows.Foundation;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;
using Windows.Storage.Streams;

static class OcrPanel
{
    sealed class Opts
    {
        public string File;
        public double L = 0.5, T = 0, R = 1, B = 0.62;
        public double Scale = 0;        // 0 = auto
        public string Prep = "max";
        public string Lang = "";
        public bool Words, Serve, Langs;
        public Opts Clone() { return (Opts)MemberwiseClone(); }
    }

    const double AutoHeight = 3600;     // "auto" enlarges so that the whole picture would be this high
    static OcrEngine engine;
    static string engineLang = "";

    static int Main(string[] args)
    {
        try { Process.GetCurrentProcess().PriorityClass = ProcessPriorityClass.BelowNormal; } catch (Exception) { }
        Console.OutputEncoding = new UTF8Encoding(false);
        Opts o = new Opts();
        string bad = Parse(args, o);
        if (bad != null) { Console.Out.WriteLine(Fail("bad-argument: " + bad)); return 2; }
        if (o.Langs) { Console.Out.WriteLine(Languages()); return 0; }
        if (o.Serve) return Serve(o);
        if (o.File == null) { Console.Out.WriteLine(Fail("no picture named")); return 2; }
        string json = Answer(o);
        Console.Out.WriteLine(json);
        return json.StartsWith("{\"ok\":true") ? 0 : 1;
    }

    static string Parse(IEnumerable<string> args, Opts o)
    {
        foreach (string a in args)
        {
            if (a.Length == 0) continue;
            if (a == "--serve") o.Serve = true;
            else if (a == "--langs") o.Langs = true;
            else if (a == "--words") o.Words = true;
            else if (a.StartsWith("--crop="))
            {
                string[] p = a.Substring(7).Split(',');
                double l, t, r, b;
                if (p.Length != 4 || !Num(p[0], out l) || !Num(p[1], out t) || !Num(p[2], out r) || !Num(p[3], out b)) return a;
                l = Math.Max(0, Math.Min(1, l)); r = Math.Max(0, Math.Min(1, r));
                t = Math.Max(0, Math.Min(1, t)); b = Math.Max(0, Math.Min(1, b));
                if (r <= l || b <= t) return a;
                o.L = l; o.T = t; o.R = r; o.B = b;
            }
            else if (a.StartsWith("--scale="))
            {
                string v = a.Substring(8);
                double s;
                if (v == "auto") o.Scale = 0;
                else if (Num(v, out s) && s >= 0.25 && s <= 8) o.Scale = s;
                else return a;
            }
            else if (a.StartsWith("--prep="))
            {
                o.Prep = a.Substring(7);
                if (o.Prep != "max" && o.Prep != "luma" && o.Prep != "none" && o.Prep != "inv") return a;
            }
            else if (a.StartsWith("--lang=")) o.Lang = a.Substring(7);
            else if (a.StartsWith("--")) return a;
            else o.File = a;
        }
        return null;
    }

    static bool Num(string s, out double v) { return double.TryParse(s, NumberStyles.Float, CultureInfo.InvariantCulture, out v); }

    static int Serve(Opts defaults)
    {
        Console.Out.WriteLine("{\"ready\":true}");
        Console.Out.Flush();
        string line;
        while ((line = Console.In.ReadLine()) != null)
        {
            line = line.Trim();
            if (line.Length == 0) continue;
            Opts o = defaults.Clone();
            o.File = null;
            string bad = Parse(line.Split('\t'), o);
            string json = bad != null ? Fail("bad-argument: " + bad) : o.File == null ? Fail("no picture named") : Answer(o);
            Console.Out.WriteLine(json);
            Console.Out.Flush();
        }
        return 0;
    }

    static string Answer(Opts o)
    {
        try { return Read(o); }
        catch (Exception e) { return Fail(e.Message); }
    }

    // waits for a Windows operation to end and gives its result (or throws its error)
    static T Wait<T>(IAsyncOperation<T> op)
    {
        if (op.Status == AsyncStatus.Started)
        {
            using (ManualResetEventSlim done = new ManualResetEventSlim(false))
            {
                op.Completed = delegate { done.Set(); };
                done.Wait();
            }
        }
        return op.GetResults();
    }

    static IBuffer Buffer(byte[] bytes)
    {
        using (DataWriter w = new DataWriter()) { w.WriteBytes(bytes); return w.DetachBuffer(); }
    }

    static string Fail(string why) { return "{\"ok\":false,\"error\":" + Quote(why) + "}"; }

    // ---- the recognition language ------------------------------------------------------------

    static string Languages()
    {
        StringBuilder sb = new StringBuilder("{\"ok\":true,\"langs\":[");
        int n = 0;
        foreach (Windows.Globalization.Language l in OcrEngine.AvailableRecognizerLanguages) sb.Append(n++ > 0 ? "," : "").Append(Quote(l.LanguageTag));
        return sb.Append("],\"max\":").Append(OcrEngine.MaxImageDimension).Append("}").ToString();
    }

    static OcrEngine Engine(string want)
    {
        if (engine != null && (want.Length == 0 || string.Equals(want, engineLang, StringComparison.OrdinalIgnoreCase))) return engine;
        OcrEngine e = null;
        if (want.Length > 0)
        {
            try { e = OcrEngine.TryCreateFromLanguage(new Windows.Globalization.Language(want)); } catch (Exception) { e = null; }
        }
        if (e == null)
        {
            // the game's list is read in English: an English recogniser first, then whatever the user has
            Windows.Globalization.Language pick = null;
            foreach (Windows.Globalization.Language l in OcrEngine.AvailableRecognizerLanguages)
            {
                string tag = l.LanguageTag.ToLowerInvariant();
                if (tag == "en-us") { pick = l; break; }
                if (pick == null && tag.StartsWith("en")) pick = l;
            }
            if (pick != null) e = OcrEngine.TryCreateFromLanguage(pick);
            if (e == null) e = OcrEngine.TryCreateFromUserProfileLanguages();
            if (e == null) foreach (Windows.Globalization.Language l in OcrEngine.AvailableRecognizerLanguages) { e = OcrEngine.TryCreateFromLanguage(l); if (e != null) break; }
        }
        if (e == null) return null;
        engine = e;
        engineLang = e.RecognizerLanguage.LanguageTag;
        return e;
    }

    // ---- one picture ---------------------------------------------------------------------------

    static string Read(Opts o)
    {
        Stopwatch sw = Stopwatch.StartNew();
        OcrEngine eng = Engine(o.Lang);
        if (eng == null) return Fail("no-ocr-language: Windows has no text recognition language installed (Settings > Time & language > Language & region > add a language with 'Optical character recognition')");

        byte[] file;
        try
        {
            using (FileStream fs = new FileStream(o.File, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
            {
                if (fs.Length > 256L * 1024 * 1024) return Fail("file too large");
                file = new byte[fs.Length];
                int got = 0;
                while (got < file.Length) { int n = fs.Read(file, got, file.Length - got); if (n <= 0) break; got += n; }
                if (got != file.Length) return Fail("file could not be read completely");
            }
        }
        catch (Exception e) { return Fail("cannot open the picture: " + e.Message); }

        BitmapDecoder dec;
        InMemoryRandomAccessStream ras = new InMemoryRandomAccessStream();
        try
        {
            DataWriter dw = new DataWriter(ras);
            dw.WriteBytes(file);
            Wait(dw.StoreAsync());
            dw.DetachStream();
            ras.Seek(0);
            file = null;
            dec = Wait(BitmapDecoder.CreateAsync(ras));
        }
        catch (Exception e) { return Fail("not a picture Windows can read: " + e.Message); }
        int W = (int)dec.PixelWidth, H = (int)dec.PixelHeight;
        int cx = (int)Math.Floor(o.L * W), cy = (int)Math.Floor(o.T * H);
        int cw = Math.Max(1, Math.Min(W - cx, (int)Math.Ceiling(o.R * W) - cx)), ch = Math.Max(1, Math.Min(H - cy, (int)Math.Ceiling(o.B * H) - cy));
        if (cw < 8 || ch < 8) return Fail("the part to read is too small");

        BitmapTransform tf = new BitmapTransform();
        tf.Bounds = new BitmapBounds { X = (uint)cx, Y = (uint)cy, Width = (uint)cw, Height = (uint)ch };
        PixelDataProvider pd = Wait(dec.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Ignore, tf, ExifOrientationMode.IgnoreExifOrientation, ColorManagementMode.DoNotColorManage));
        byte[] px = pd.DetachPixelData();
        ras.Dispose();
        long tLoad = sw.ElapsedMilliseconds;

        // how much to enlarge: small list text (a 1080p picture has rows of about 13 px) is read far
        // better at two to three times the size
        double max = OcrEngine.MaxImageDimension;
        double scale = o.Scale > 0 ? o.Scale : Math.Max(1, Math.Min(4, Math.Round(AutoHeight / H * 2) / 2));
        scale = Math.Min(scale, Math.Min(max / cw, max / ch));
        int sw2 = Math.Max(1, (int)Math.Round(cw * scale)), sh2 = Math.Max(1, (int)Math.Round(ch * scale));

        SoftwareBitmap bmp;
        if (o.Prep == "none")
        {
            byte[] big = scale == 1 ? px : ScaleBgra(px, cw, ch, sw2, sh2);
            bmp = SoftwareBitmap.CreateCopyFromBuffer(Buffer(big), BitmapPixelFormat.Bgra8, sw2, sh2, BitmapAlphaMode.Ignore);
        }
        else
        {
            byte[] g = Grey(px, cw, ch, o.Prep);
            byte[] big = scale == 1 ? g : ScaleGrey(g, cw, ch, sw2, sh2);
            // the recogniser takes grey as BGRA; one channel in, four out
            byte[] bgra = new byte[sw2 * sh2 * 4];
            for (int i = 0, j = 0; i < big.Length; i++, j += 4) { byte v = big[i]; bgra[j] = v; bgra[j + 1] = v; bgra[j + 2] = v; bgra[j + 3] = 255; }
            bmp = SoftwareBitmap.CreateCopyFromBuffer(Buffer(bgra), BitmapPixelFormat.Bgra8, sw2, sh2, BitmapAlphaMode.Ignore);
        }
        long tPrep = sw.ElapsedMilliseconds;

        OcrResult res = Wait(eng.RecognizeAsync(bmp));
        bmp.Dispose();
        long tOcr = sw.ElapsedMilliseconds;

        StringBuilder sb = new StringBuilder(4096);
        sb.Append("{\"ok\":true,\"lines\":[");
        int ln = 0;
        foreach (OcrLine line in res.Lines)
        {
            double x0 = double.MaxValue, y0 = double.MaxValue, x1 = double.MinValue, y1 = double.MinValue;
            StringBuilder ws = new StringBuilder();
            int wn = 0;
            foreach (OcrWord w in line.Words)
            {
                Windows.Foundation.Rect r = w.BoundingRect;
                x0 = Math.Min(x0, r.X); y0 = Math.Min(y0, r.Y); x1 = Math.Max(x1, r.X + r.Width); y1 = Math.Max(y1, r.Y + r.Height);
                if (o.Words)
                {
                    ws.Append(wn++ > 0 ? "," : "").Append("{\"text\":").Append(Quote(w.Text));
                    Box(ws, r.X, r.Y, r.X + r.Width, r.Y + r.Height, cx, cy, scale);
                    ws.Append("}");
                }
            }
            if (x1 < x0) continue;
            sb.Append(ln++ > 0 ? "," : "").Append("{\"text\":").Append(Quote(line.Text));
            Box(sb, x0, y0, x1, y1, cx, cy, scale);
            if (o.Words) sb.Append(",\"words\":[").Append(ws).Append("]");
            sb.Append("}");
        }
        sb.Append("],\"lang\":").Append(Quote(engineLang));
        sb.Append(",\"ms\":").Append(sw.ElapsedMilliseconds);
        sb.Append(",\"cpu\":").Append((long)Process.GetCurrentProcess().TotalProcessorTime.TotalMilliseconds);
        sb.Append(",\"w\":").Append(W).Append(",\"h\":").Append(H);
        sb.Append(",\"crop\":[").Append(cx).Append(",").Append(cy).Append(",").Append(cw).Append(",").Append(ch).Append("]");
        sb.Append(",\"scale\":").Append(scale.ToString("0.###", CultureInfo.InvariantCulture));
        sb.Append(",\"t\":[").Append(tLoad).Append(",").Append(tPrep - tLoad).Append(",").Append(tOcr - tPrep).Append("]}");
        return sb.ToString();
    }

    static void Box(StringBuilder sb, double x0, double y0, double x1, double y1, int cx, int cy, double scale)
    {
        sb.Append(",\"x\":").Append((int)Math.Round(cx + x0 / scale)).Append(",\"y\":").Append((int)Math.Round(cy + y0 / scale));
        sb.Append(",\"w\":").Append((int)Math.Round((x1 - x0) / scale)).Append(",\"h\":").Append((int)Math.Round((y1 - y0) / scale));
    }

    // ---- pixels ----------------------------------------------------------------------------------

    static byte[] Grey(byte[] px, int w, int h, string how)
    {
        byte[] g = new byte[w * h];
        if (how == "luma")
        {
            for (int i = 0, j = 0; i < g.Length; i++, j += 4) g[i] = (byte)((px[j] * 29 + px[j + 1] * 150 + px[j + 2] * 77) >> 8);
        }
        else
        {
            bool inv = how == "inv";
            for (int i = 0, j = 0; i < g.Length; i++, j += 4)
            {
                byte b = px[j], gr = px[j + 1], r = px[j + 2];
                byte m = b > gr ? b : gr;
                if (r > m) m = r;
                g[i] = inv ? (byte)(255 - m) : m;
            }
        }
        return g;
    }

    // Catmull-Rom enlargement, one channel (rows, then columns)
    static byte[] ScaleGrey(byte[] src, int w, int h, int W2, int H2)
    {
        int[] xi; int[] xw; Taps(w, W2, out xi, out xw);
        int[] yi; int[] yw; Taps(h, H2, out yi, out yw);
        int[] mid = new int[W2 * h];
        for (int y = 0; y < h; y++)
        {
            int row = y * w, o = y * W2;
            for (int x = 0; x < W2; x++)
            {
                int k = x * 4;
                mid[o + x] = (src[row + xi[k]] * xw[k] + src[row + xi[k + 1]] * xw[k + 1] + src[row + xi[k + 2]] * xw[k + 2] + src[row + xi[k + 3]] * xw[k + 3]) >> 6;
            }
        }
        byte[] dst = new byte[W2 * H2];
        for (int y = 0; y < H2; y++)
        {
            int k = y * 4, o = y * W2;
            int r0 = yi[k] * W2, r1 = yi[k + 1] * W2, r2 = yi[k + 2] * W2, r3 = yi[k + 3] * W2;
            int w0 = yw[k], w1 = yw[k + 1], w2 = yw[k + 2], w3 = yw[k + 3];
            for (int x = 0; x < W2; x++)
            {
                int v = (mid[r0 + x] * w0 + mid[r1 + x] * w1 + mid[r2 + x] * w2 + mid[r3 + x] * w3 + (1 << 13)) >> 14;
                dst[o + x] = (byte)(v < 0 ? 0 : v > 255 ? 255 : v);
            }
        }
        return dst;
    }

    static byte[] ScaleBgra(byte[] src, int w, int h, int W2, int H2)
    {
        byte[] dst = new byte[W2 * H2 * 4];
        byte[] one = new byte[w * h];
        for (int c = 0; c < 3; c++)
        {
            for (int i = 0, j = c; i < one.Length; i++, j += 4) one[i] = src[j];
            byte[] big = ScaleGrey(one, w, h, W2, H2);
            for (int i = 0, j = c; i < big.Length; i++, j += 4) dst[j] = big[i];
        }
        for (int j = 3; j < dst.Length; j += 4) dst[j] = 255;
        return dst;
    }

    // for every target position: four source positions and their weights (sum 1024)
    static void Taps(int n, int N2, out int[] idx, out int[] wgt)
    {
        idx = new int[N2 * 4]; wgt = new int[N2 * 4];
        double step = (double)n / N2;
        for (int i = 0; i < N2; i++)
        {
            double s = (i + 0.5) * step - 0.5;
            int b = (int)Math.Floor(s);
            double t = s - b;
            double[] c = {
                ((-t + 2) * t - 1) * t / 2,
                ((3 * t - 5) * t * t + 2) / 2,
                ((-3 * t + 4) * t + 1) * t / 2,
                (t - 1) * t * t / 2 };
            int sum = 0;
            for (int k = 0; k < 4; k++)
            {
                int p = b - 1 + k;
                idx[i * 4 + k] = p < 0 ? 0 : p >= n ? n - 1 : p;
                wgt[i * 4 + k] = (int)Math.Round(c[k] * 1024);
                sum += wgt[i * 4 + k];
            }
            wgt[i * 4 + 1] += 1024 - sum;
        }
    }

    static string Quote(string s)
    {
        StringBuilder sb = new StringBuilder(s.Length + 2);
        sb.Append('"');
        foreach (char c in s)
        {
            if (c == '"' || c == '\\') sb.Append('\\').Append(c);
            else if (c < 0x20 || c > 0x7e) sb.Append("\\u").Append(((int)c).ToString("x4"));
            else sb.Append(c);
        }
        return sb.Append('"').ToString();
    }
}
