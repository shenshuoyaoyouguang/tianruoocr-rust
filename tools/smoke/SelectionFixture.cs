// 独立桌面夹具：真实绘制帧与底层输入逐条落盘，不主动捕获鼠标。
using System;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

sealed class SelectionFixture : Form {
    [DllImport("dwmapi.dll")] static extern int DwmFlush();
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    readonly string _out;
    readonly StreamWriter _events, _frames;
    readonly Timer _timer = new Timer();
    int _frame, _sequence, _paintedFrame = -1;
    bool _final, _acknowledged;
    Color _color = Color.Red;

    SelectionFixture(string output, Point? position) {
        _out = output;
        Directory.CreateDirectory(output);
        _events = new StreamWriter(Path.Combine(output, "events.jsonl"), false, new UTF8Encoding(false));
        _frames = new StreamWriter(Path.Combine(output, "frames.jsonl"), false, new UTF8Encoding(false));
        Text = "TianruoSelectionFixture";
        StartPosition = FormStartPosition.Manual;
        ClientSize = new Size(560, 420);
        FormBorderStyle = FormBorderStyle.FixedToolWindow;
        Rectangle work = Screen.PrimaryScreen.WorkingArea;
        if (position.HasValue) work = Screen.FromPoint(position.Value).WorkingArea;
        else foreach (Screen screen in Screen.AllScreens)
            if (screen.WorkingArea.Width >= Width && screen.WorkingArea.Height >= Height) { work = screen.WorkingArea; break; }
        Location = position ?? new Point(work.Left + (work.Width - Width) / 2, work.Top + (work.Height - Height) / 2);
        if (!work.Contains(Bounds)) throw new InvalidOperationException("可用屏幕无法完整显示夹具，请使用 --x 和 --y 指定位置");
        DoubleBuffered = true;
        TopMost = true;
        _timer.Interval = 80;
        _timer.Tick += delegate {
            if (!_final && File.Exists(Path.Combine(_out, "final-frame.request"))) _final = true;
            if (_acknowledged) return;
            _frame++;
            _color = _final ? Color.Lime : (_frame % 2 == 0 ? Color.Red : Color.Blue);
            Refresh();
            DwmFlush();
            if (_final && _paintedFrame == _frame) {
                File.WriteAllText(Path.Combine(_out, "final-frame.ready"), _frame.ToString());
                _acknowledged = true;
            }
        };
        Shown += delegate {
            Point p = PointToScreen(Point.Empty);
            if (!Screen.FromControl(this).WorkingArea.Contains(new Rectangle(p, ClientSize)))
                throw new InvalidOperationException("夹具客户区没有完整位于可用屏幕内");
            File.WriteAllText(Path.Combine(_out, "fixture.json"),
                "{\"pid\":" + System.Diagnostics.Process.GetCurrentProcess().Id +
                ",\"hwnd\":" + Handle.ToInt64() + ",\"x\":" + p.X + ",\"y\":" + p.Y +
                ",\"width\":" + ClientSize.Width + ",\"height\":" + ClientSize.Height +
                ",\"client_visible\":true,\"static_points\":[[40,40],[460,340]],\"dynamic_point\":[150,150]}");
            Activate();
            _timer.Start();
        };
    }
    protected override void OnPaint(PaintEventArgs e) {
        e.Graphics.Clear(Color.FromArgb(37, 83, 129));
        using (var brush = new SolidBrush(_color)) e.Graphics.FillRectangle(brush, 120, 120, 120, 80);
        // 帧号避开被检查的纯色区域和选区边缘。
        e.Graphics.DrawString(_frame.ToString(), Font, Brushes.White, 480, 390);
        _frames.WriteLine("{\"utc\":\"" + DateTime.UtcNow.ToString("O") + "\",\"frame\":" + _frame +
            ",\"r\":" + _color.R + ",\"g\":" + _color.G + ",\"b\":" + _color.B + "}");
        _frames.Flush();
        _paintedFrame = _frame;
        base.OnPaint(e);
    }
    protected override void WndProc(ref Message m) {
        if (_events != null && m.Msg >= 0x200 && m.Msg <= 0x20E) {
            long raw = m.LParam.ToInt64();
            _events.WriteLine("{\"sequence\":" + (++_sequence) + ",\"utc\":\"" + DateTime.UtcNow.ToString("O") +
                "\",\"message\":" + m.Msg + ",\"x\":" + (short)(raw & 65535) +
                ",\"y\":" + (short)((raw >> 16) & 65535) + ",\"frame\":" + _frame +
                ",\"wParam\":" + m.WParam.ToInt64() + ",\"lParam\":" + raw + "}");
            _events.Flush();
        }
        base.WndProc(ref m);
    }
    protected override void Dispose(bool disposing) {
        if (disposing) { _timer.Dispose(); _events.Dispose(); _frames.Dispose(); }
        base.Dispose(disposing);
    }
    [STAThread] static int Main(string[] args) {
        if ((args.Length != 2 && args.Length != 6) || args[0] != "--out-dir") return 2;
        Point? position = null;
        if (args.Length == 6) {
            int x, y;
            if (args[2] != "--x" || args[4] != "--y" || !int.TryParse(args[3], out x) || !int.TryParse(args[5], out y)) return 2;
            position = new Point(x, y);
        }
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        Application.EnableVisualStyles();
        Application.Run(new SelectionFixture(Path.GetFullPath(args[1]), position));
        return 0;
    }
}
