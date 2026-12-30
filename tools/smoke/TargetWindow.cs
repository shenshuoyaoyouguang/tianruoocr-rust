// Borderless window that shows a PNG 1:1 at a fixed screen rectangle, so the
// desktop-smoke screenshot test has known text on the desktop to select.
// Usage: TargetWindow.exe <image> <x> <y> <w> <h>
using System;
using System.Drawing;
using System.Windows.Forms;

static class Program {
    [STAThread]
    static int Main(string[] args) {
        if (args.Length < 5) { Console.Error.WriteLine("usage: TargetWindow <image> <x> <y> <w> <h>"); return 2; }
        int x = int.Parse(args[1]), y = int.Parse(args[2]), w = int.Parse(args[3]), h = int.Parse(args[4]);
        var img = Image.FromFile(args[0]);
        var f = new Form();
        f.Text = "TIANRUO-SMOKE-TARGET";
        f.StartPosition = FormStartPosition.Manual;
        f.Bounds = new Rectangle(x, y, w, h);
        f.FormBorderStyle = FormBorderStyle.None;
        f.ShowInTaskbar = false;
        var pb = new PictureBox { Image = img, SizeMode = PictureBoxSizeMode.StretchImage, Dock = DockStyle.Fill, BackColor = Color.White };
        f.Controls.Add(pb);
        f.Shown += (s, e) => { f.Activate(); };
        f.Show();
        Application.Run(f);
        return 0;
    }
}
