// OLE drag-and-drop driver used by tools/smoke/desktop-smoke.ps1.
// A tiny topmost form starts the drag on the left button, moves the cursor to
// the drop target and hands a CF_HDROP file list to whatever window is there.
// Usage: DropFile.exe <path> <targetX> <targetY> <startX> <startY>
using System;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

static class Program {
    [DllImport("user32.dll")] static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
    const uint LEFTDOWN = 0x0002, LEFTUP = 0x0004;
    static volatile bool ended = false;

    [STAThread]
    static int Main(string[] args) {
        if (args.Length < 5) { Console.Error.WriteLine("usage: DropFile <path> <targetX> <targetY> <startX> <startY>"); return 2; }
        string path = Path.GetFullPath(args[0]);
        if (!File.Exists(path)) { Console.Error.WriteLine("missing file: " + path); return 3; }
        int x = int.Parse(args[1]), y = int.Parse(args[2]);
        int sx = int.Parse(args[3]), sy = int.Parse(args[4]);
        var form = new Form();
        form.ShowInTaskbar = false;
        form.FormBorderStyle = FormBorderStyle.None;
        form.StartPosition = FormStartPosition.Manual;
        form.Bounds = new Rectangle(sx - 8, sy - 8, 16, 16);
        form.BackColor = Color.FromArgb(200, 220, 255);
        form.TopMost = true;
        form.Show();
        form.Activate();
        Thread.Sleep(250);
        SetCursorPos(sx, sy);
        Thread.Sleep(120);
        mouse_event(LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
        for (int i = 0; i < 8; i++) { Application.DoEvents(); Thread.Sleep(20); }
        var mover = new Thread(() => {
            Thread.Sleep(250);
            if (!ended) {
                for (int i = 1; i <= 20; i++) {
                    if (ended) break;
                    SetCursorPos(sx + (x - sx) * i / 20, sy + (y - sy) * i / 20);
                    Thread.Sleep(25);
                }
            }
            if (!ended) Thread.Sleep(700);
            mouse_event(LEFTUP, 0, 0, 0, UIntPtr.Zero);
        });
        mover.Start();
        var data = new DataObject(DataFormats.FileDrop, new string[] { path });
        var watch = System.Diagnostics.Stopwatch.StartNew();
        DragDropEffects eff = form.DoDragDrop(data, DragDropEffects.Copy);
        watch.Stop();
        ended = true;
        Console.WriteLine("DRAGDROP_RETURN effect=" + eff + " elapsed_ms=" + watch.ElapsedMilliseconds);
        mover.Join(3000);
        form.Close();
        return 0;
    }
}
