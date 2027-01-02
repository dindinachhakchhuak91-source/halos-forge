// The Halos Forge installer. No admin rights: it installs for the person who runs it.
// One program does both jobs: with files packed onto its end (see build.py) it installs;
// without them it is the uninstaller. Built with the C# 5 compiler that is part of Windows.
//
// Without a window: setup.exe /S [/D=folder] [/NODESKTOP]   and   uninstall.exe /S
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

[assembly: AssemblyTitle("Halos Forge Setup")]
[assembly: AssemblyProduct("Halos Forge")]
[assembly: AssemblyVersion("0.1.8.0")]

static class Lzms
{
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool CreateDecompressor(uint algorithm, IntPtr alloc, out IntPtr handle);
    [DllImport("cabinet.dll", SetLastError = true)]
    static extern bool Decompress(IntPtr h, byte[] from, IntPtr fromSize, byte[] to, IntPtr toSize, out IntPtr done);
    [DllImport("cabinet.dll")]
    static extern bool CloseDecompressor(IntPtr h);

    public static void Unpack(byte[] from, int n, byte[] to, int size)
    {
        IntPtr h, done;
        if (!CreateDecompressor(5, IntPtr.Zero, out h)) throw new Exception("Windows can't unpack the files (" + Marshal.GetLastWin32Error() + ").");
        try
        {
            if (!Decompress(h, from, (IntPtr)n, to, (IntPtr)size, out done) || (long)done != size)
                throw new Exception("The setup file is damaged. Please download it again.");
        }
        finally { CloseDecompressor(h); }
    }
}

static class Job
{
    public const string Name = "Halos Forge";
    const string Key = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\HalosForge";
    const string Magic = "HALOSPK1";
    const string List = "installed.txt";
    // Project files (.hls) show the logo and open in Halos. Exported files are left alone.
    const string Ext = @"Software\Classes\.hls", Kind = "HalosForge.Project";
    static readonly string Me = Application.ExecutablePath;

    public static string DefaultFolder()
    {
        using (var k = Registry.CurrentUser.OpenSubKey(Key))
        {
            var old = k == null ? null : k.GetValue("InstallLocation") as string;
            if (!string.IsNullOrEmpty(old)) return old;
        }
        return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", Name);
    }

    static string StartLink() { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), Name + ".lnk"); }
    static string DesktopLink() { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), Name + ".lnk"); }

    /// Where a program's header says where its signature is (offset and size, 4 bytes each).
    static long SignatureSlot(Stream s)
    {
        var r = new BinaryReader(s);
        s.Position = 0x3C;
        long optional = r.ReadUInt32() + 24;
        s.Position = optional;
        return optional + (r.ReadUInt16() == 0x20B ? 144 : 128);
    }

    /// Where the packed files start, or -1 when there are none. They are at the end of the
    /// program, or just before its signature once it is signed.
    static long PackStart(Stream s)
    {
        var r = new BinaryReader(s);
        s.Position = SignatureSlot(s);
        long signed = r.ReadUInt32();
        long end = signed > 0 ? signed : s.Length;
        if (end < 16 || end > s.Length) return -1;
        s.Position = end - 16;
        long at = r.ReadInt64();
        return System.Text.Encoding.ASCII.GetString(r.ReadBytes(8)) == Magic ? at : -1;
    }

    public static bool HasFiles()
    {
        using (var s = File.OpenRead(Me)) return PackStart(s) >= 0;
    }

    /// Halos (or, as "halos-mcp", its AI connector) running from this folder.
    public static bool Running(string dir, string name = "halos")
    {
        foreach (var p in Process.GetProcessesByName(name))
        {
            try { if (string.Equals(Path.GetDirectoryName(p.MainModule.FileName), dir.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase)) return true; }
            catch { }
        }
        return false;
    }

    /// Makes room for a new file. One in use (the connector, while an AI app is open) can't be
    /// deleted, but it can be renamed; it goes the next time.
    static void Clear(string path)
    {
        if (File.Exists(path + ".old")) try { File.Delete(path + ".old"); } catch { }
        if (!File.Exists(path)) return;
        try { File.Delete(path); }
        catch (UnauthorizedAccessException) { File.Move(path, path + ".old"); }
    }

    public static void Install(string dir, bool desktop, Action<double> progress)
    {
        dir = Path.GetFullPath(dir).TrimEnd('\\');
        if (Running(dir)) throw new Exception("Halos Forge is open. Close it and try again.");
        Directory.CreateDirectory(dir);
        long bytes = 0;
        using (var s = File.OpenRead(Me))
        {
            long start = PackStart(s);
            s.Position = start;
            var r = new BinaryReader(s);
            long total = r.ReadInt64();
            int files = r.ReadInt32();
            var root = Path.GetPathRoot(dir);
            if (root.Length == 3 && new DriveInfo(root).AvailableFreeSpace < total + (50L << 20))
                throw new Exception("Not enough space on " + root + "  Halos Forge needs " + (total >> 20) + " MB.");
            var names = new List<string>();
            for (int i = 0; i < files; i++)
            {
                var name = r.ReadString();
                var hash = r.ReadBytes(32);
                int parts = r.ReadInt32();
                var path = Path.Combine(dir, name);
                // Written beside the old file, so a failure never leaves half of one.
                using (var f = File.Create(path + ".new"))
                using (var sha = SHA256.Create())
                {
                    for (int k = 0; k < parts; k++)
                    {
                        int raw = r.ReadInt32(), n = r.ReadInt32();
                        var to = new byte[raw];
                        Lzms.Unpack(r.ReadBytes(n), n, to, raw);
                        f.Write(to, 0, raw);
                        sha.TransformBlock(to, 0, raw, null, 0);
                        bytes += raw;
                        progress((double)bytes / total);
                    }
                    sha.TransformFinalBlock(new byte[0], 0, 0);
                    for (int b = 0; b < 32; b++)
                        if (sha.Hash[b] != hash[b]) throw new Exception("The setup file is damaged. Please download it again.");
                }
                Clear(path);
                File.Move(path + ".new", path);
                names.Add(name);
            }
            // The uninstaller: this program without the files.
            var un = Path.Combine(dir, "uninstall.exe");
            if (!string.Equals(un, Me, StringComparison.OrdinalIgnoreCase))
                using (var f = File.Create(un))
                {
                    s.Position = 0;
                    var stub = r.ReadBytes((int)start);
                    // The signature stays behind with the files, so the header can't point to it.
                    Array.Clear(stub, (int)SignatureSlot(new MemoryStream(stub)), 8);
                    f.Write(stub, 0, stub.Length);
                }
            File.WriteAllLines(Path.Combine(dir, List), names.ToArray());
        }
        var exe = Path.Combine(dir, "halos.exe");
        var icon = Path.Combine(dir, "halos.ico");
        Link(StartLink(), exe, icon);
        if (desktop) Link(DesktopLink(), exe, icon);
        Claim(exe, icon);
        using (var k = Registry.CurrentUser.CreateSubKey(Key))
        {
            var un = "\"" + Path.Combine(dir, "uninstall.exe") + "\"";
            k.SetValue("DisplayName", Name);
            k.SetValue("DisplayVersion", "0.1.8");
            k.SetValue("DisplayIcon", icon);
            k.SetValue("Publisher", "Halos");
            k.SetValue("InstallLocation", dir);
            k.SetValue("UninstallString", un);
            k.SetValue("QuietUninstallString", un + " /S");
            k.SetValue("EstimatedSize", (int)(bytes >> 10), RegistryValueKind.DWord);
            k.SetValue("NoModify", 1, RegistryValueKind.DWord);
            k.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
    }

    [DllImport("shell32.dll")]
    static extern void SHChangeNotify(int what, uint how, IntPtr a, IntPtr b);

    static void Claim(string exe, string icon)
    {
        using (var k = Registry.CurrentUser.CreateSubKey(@"Software\Classes\" + Kind))
        {
            k.SetValue("", "Halos Project");
            using (var i = k.CreateSubKey("DefaultIcon")) i.SetValue("", "\"" + icon + "\"");
            using (var c = k.CreateSubKey(@"shell\open\command")) c.SetValue("", "\"" + exe + "\" \"%1\"");
        }
        using (var k = Registry.CurrentUser.CreateSubKey(Ext))
        {
            k.SetValue("", Kind);
            using (var o = k.CreateSubKey("OpenWithProgids")) o.SetValue(Kind, "");
        }
        // Explorer shows the new icons at once.
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
    }

    /// Lets go of project files, unless another copy or program has them.
    static void Unclaim(string dir)
    {
        using (var c = Registry.CurrentUser.OpenSubKey(@"Software\Classes\" + Kind + @"\shell\open\command"))
        {
            var cmd = c == null ? null : c.GetValue("") as string;
            if (cmd == null || !cmd.StartsWith("\"" + Path.Combine(dir, "halos.exe") + "\"", StringComparison.OrdinalIgnoreCase)) return;
        }
        Registry.CurrentUser.DeleteSubKeyTree(@"Software\Classes\" + Kind, false);
        using (var k = Registry.CurrentUser.OpenSubKey(Ext, true))
            if (k != null)
            {
                if (k.GetValue("") as string == Kind) k.DeleteValue("", false);
                using (var o = k.OpenSubKey("OpenWithProgids", true)) if (o != null) o.DeleteValue(Kind, false);
            }
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
    }

    static object Call(object o, string name, BindingFlags how, params object[] args)
    {
        return o.GetType().InvokeMember(name, how, null, o, args);
    }

    static void Link(string at, string exe, string icon)
    {
        var shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        var l = Call(shell, "CreateShortcut", BindingFlags.InvokeMethod, at);
        Call(l, "TargetPath", BindingFlags.SetProperty, exe);
        Call(l, "WorkingDirectory", BindingFlags.SetProperty, Path.GetDirectoryName(exe));
        Call(l, "IconLocation", BindingFlags.SetProperty, icon);
        Call(l, "Save", BindingFlags.InvokeMethod);
    }

    /// Removes a shortcut only when it starts the copy in `dir`.
    static void Unlink(string at, string dir)
    {
        if (!File.Exists(at)) return;
        var shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        var l = Call(shell, "CreateShortcut", BindingFlags.InvokeMethod, at);
        var to = (string)Call(l, "TargetPath", BindingFlags.GetProperty);
        if (string.Equals(to, Path.Combine(dir, "halos.exe"), StringComparison.OrdinalIgnoreCase)) File.Delete(at);
    }

    /// Removes what was installed and nothing else: projects are never touched.
    public static void Uninstall()
    {
        var dir = Path.GetDirectoryName(Me);
        if (Running(dir)) throw new Exception("Halos Forge is open. Close it and try again.");
        if (Running(dir, "halos-mcp")) throw new Exception("An AI app is using Halos Forge. Close it and try again.");
        var list = Path.Combine(dir, List);
        if (!File.Exists(list)) throw new Exception("Halos Forge isn't installed in this folder.");
        foreach (var n in File.ReadAllLines(list))
            if (n.Length > 0 && n == Path.GetFileName(n))
            {
                File.Delete(Path.Combine(dir, n));
                File.Delete(Path.Combine(dir, n + ".old"));
            }
        File.Delete(list);
        Unlink(StartLink(), dir);
        Unlink(DesktopLink(), dir);
        Unclaim(dir);
        using (var k = Registry.CurrentUser.OpenSubKey(Key))
            if (k != null && string.Equals(k.GetValue("InstallLocation") as string, dir, StringComparison.OrdinalIgnoreCase))
                Registry.CurrentUser.DeleteSubKey(Key, false);
        // A running program can't delete itself: Windows does it a moment later, and the
        // folder goes only if it is empty.
        Process.Start(new ProcessStartInfo("cmd.exe", "/d /c ping -n 3 127.0.0.1 >nul & del \"" + Me + "\" & rmdir \"" + dir + "\"") { CreateNoWindow = true, UseShellExecute = false, WorkingDirectory = Path.GetTempPath() });
    }
}

class SetupWindow : Form
{
    static readonly Color Bg = Color.FromArgb(20, 20, 20), Field = Color.FromArgb(38, 38, 38), Ink = Color.FromArgb(238, 238, 236), Dim = Color.FromArgb(150, 150, 148), Light = Color.FromArgb(240, 238, 230);
    readonly bool removing;
    readonly float k;
    readonly Label title = new Label(), note = new Label(), folder = new Label();
    readonly Button main = new Button(), change = new Button();
    readonly CheckBox desktop = new CheckBox();
    readonly Panel bar = new Panel(), fill = new Panel();
    string dir;
    bool busy, done;

    int S(int v) { return (int)Math.Round(v * k); }

    public SetupWindow(bool removing)
    {
        this.removing = removing;
        using (var g = Graphics.FromHwnd(IntPtr.Zero)) k = g.DpiX / 96f;
        dir = removing ? Path.GetDirectoryName(Application.ExecutablePath) : Job.DefaultFolder();
        AutoScaleMode = AutoScaleMode.None;
        Text = removing ? "Uninstall Halos Forge" : "Halos Forge Setup";
        ClientSize = new Size(S(460), S(300));
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = Bg;
        ForeColor = Ink;
        Font = new Font("Segoe UI", 9.75f);
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);

        var logo = new PictureBox { SizeMode = PictureBoxSizeMode.Zoom, Bounds = new Rectangle(S(28), S(28), S(52), S(52)) };
        logo.Image = Image.FromStream(Assembly.GetExecutingAssembly().GetManifestResourceStream("logo.png"));
        title.Font = new Font("Segoe UI Semibold", 16f);
        title.Bounds = new Rectangle(S(94), S(24), S(340), S(34));
        note.ForeColor = Dim;
        note.Bounds = new Rectangle(S(96), S(58), S(340), S(44));
        title.Text = "Halos Forge";
        note.Text = removing ? "Remove it from this computer? Your projects stay." : "Video, animation, picture and sound editing.";

        folder.Bounds = new Rectangle(S(28), S(124), S(314), S(34));
        folder.BackColor = Field;
        folder.AutoEllipsis = true;
        folder.TextAlign = ContentAlignment.MiddleLeft;
        folder.Padding = new Padding(S(8), 0, S(4), 0);
        folder.UseMnemonic = false;
        folder.Text = dir;
        Style(change, "Change", new Rectangle(S(350), S(124), S(82), S(34)), Field, Ink);
        change.Click += delegate { PickFolder(); };
        desktop.Text = "Desktop shortcut";
        desktop.Checked = true;
        desktop.Bounds = new Rectangle(S(28), S(172), S(300), S(26));

        bar.Bounds = new Rectangle(S(28), S(140), S(404), S(6));
        bar.BackColor = Field;
        bar.Visible = false;
        fill.BackColor = Light;
        fill.Bounds = new Rectangle(0, 0, 0, S(6));
        bar.Controls.Add(fill);

        Style(main, removing ? "Uninstall" : "Install", new Rectangle(S(312), S(236), S(120), S(38)), Light, Color.Black);
        main.Click += delegate { Go(); };
        AcceptButton = main;
        folder.Visible = change.Visible = desktop.Visible = !removing;
        Controls.AddRange(new Control[] { logo, title, note, folder, change, desktop, bar, main });
        FormClosing += delegate(object o, FormClosingEventArgs e) { if (busy) e.Cancel = true; };
    }

    static void Style(Button b, string text, Rectangle r, Color back, Color ink)
    {
        b.Text = text;
        b.Bounds = r;
        b.FlatStyle = FlatStyle.Flat;
        b.FlatAppearance.BorderSize = 0;
        b.BackColor = back;
        b.ForeColor = ink;
    }

    void PickFolder()
    {
        using (var d = new FolderBrowserDialog { Description = "Install Halos Forge in:" })
            if (d.ShowDialog(this) == DialogResult.OK)
            {
                // Always a folder of its own.
                dir = Path.GetFileName(d.SelectedPath) == Job.Name ? d.SelectedPath : Path.Combine(d.SelectedPath, Job.Name);
                folder.Text = dir;
            }
    }

    public void ShowBusy()
    {
        busy = true;
        folder.Visible = change.Visible = desktop.Visible = main.Visible = false;
        bar.Visible = !removing;
        note.Text = removing ? "Removing…" : "Installing…";
    }

    public void ShowProgress(double v) { fill.Width = (int)(bar.Width * v); }

    public void ShowDone(string error)
    {
        busy = false;
        done = error == null;
        bar.Visible = false;
        main.Visible = true;
        if (done)
        {
            note.Text = removing ? "Removed." : "Ready. You'll find it in the Start menu.";
            main.Text = removing ? "Close" : "Open";
        }
        else
        {
            note.Text = error;
            main.Text = "Try Again";
            folder.Visible = change.Visible = desktop.Visible = !removing;
        }
    }

    void Go()
    {
        if (done)
        {
            if (!removing) Process.Start(new ProcessStartInfo(Path.Combine(dir, "halos.exe")) { WorkingDirectory = dir });
            Close();
            return;
        }
        bool link = desktop.Checked;
        ShowBusy();
        new Thread(delegate()
        {
            string error = null;
            try
            {
                if (removing) Job.Uninstall();
                else Job.Install(dir, link, delegate(double v) { BeginInvoke((Action)delegate { ShowProgress(v); }); });
            }
            catch (Exception e) { error = e.Message; }
            BeginInvoke((Action)delegate { ShowDone(error); });
        }) { IsBackground = true }.Start();
    }
}

static class Start
{
    [STAThread]
    static int Main(string[] args)
    {
        Application.EnableVisualStyles();
        bool silent = false, desktop = true, removing = !Job.HasFiles();
        string dir = Job.DefaultFolder();
        foreach (var a in args)
        {
            if (a.Equals("/S", StringComparison.OrdinalIgnoreCase)) silent = true;
            else if (a.Equals("/NODESKTOP", StringComparison.OrdinalIgnoreCase)) desktop = false;
            else if (a.StartsWith("/D=", StringComparison.OrdinalIgnoreCase)) dir = a.Substring(3);
        }
#if SHOT
        // Pictures of the window, for checking how it looks.
        foreach (bool r in new[] { false, true })
        {
            var w = new SetupWindow(r) { StartPosition = FormStartPosition.Manual, Location = new Point(-5000, -5000), ShowInTaskbar = false };
            w.Show();
            for (int i = 0; i < 4; i++)
            {
                if (i == 1) { w.ShowBusy(); w.ShowProgress(0.6); }
                if (i == 2) w.ShowDone(null);
                if (i == 3) w.ShowDone("Halos Forge is open. Close it and try again.");
                Application.DoEvents();
                using (var b = new Bitmap(w.Width, w.Height)) { w.DrawToBitmap(b, new Rectangle(0, 0, w.Width, w.Height)); b.Save(Path.Combine(args[0], (r ? "un" : "in") + i + ".png")); }
            }
            w.Hide();
        }
        return 0;
#else
        if (!silent) { Application.Run(new SetupWindow(removing)); return 0; }
        try
        {
            if (removing) Job.Uninstall(); else Job.Install(dir, desktop, delegate { });
            return 0;
        }
        catch (Exception e) { Console.Error.WriteLine(e.Message); return 1; }
#endif
    }
}
