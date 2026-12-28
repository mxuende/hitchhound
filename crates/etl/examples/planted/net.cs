// A .NET program with a window that stands still on order, for examples/whole.rs.
// csc /target:exe /out:netapp.exe net.cs, and its add-on: csc /target:library /define:ADDON /out:NetAddOn.dll net.cs
using System;
using System.Diagnostics;
using System.Threading;

public static class Work
{
    public static void Sleep(int ms) { Thread.Sleep(ms); }
    public static double Compute(int ms)
    {
        double x = 1;
        for (var t = Stopwatch.StartNew(); t.ElapsedMilliseconds < ms;)
            for (int i = 0; i < 1000; i++) x = Math.Sqrt(x + i);
        return x;
    }
}

#if !ADDON
public class Window : System.Windows.Forms.Form
{
    [System.Runtime.InteropServices.DllImport("user32")] static extern bool SetForegroundWindow(IntPtr w);
    [System.Runtime.InteropServices.DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [System.Runtime.InteropServices.DllImport("user32")] static extern bool BringWindowToTop(IntPtr w);
    [System.Runtime.InteropServices.DllImport("user32")] static extern bool SetCursorPos(int x, int y);
    [System.Runtime.InteropServices.DllImport("user32")] static extern int GetWindowThreadProcessId(IntPtr w, IntPtr pid);
    [System.Runtime.InteropServices.DllImport("user32")] static extern bool AttachThreadInput(int one, int other, bool on);
    [System.Runtime.InteropServices.DllImport("user32")] static extern void mouse_event(uint what, uint x, uint y, uint data, UIntPtr extra);
    [System.Runtime.InteropServices.DllImport("kernel32")] static extern int GetCurrentThreadId();
    [System.Runtime.InteropServices.DllImport("sleeper.dll")] static extern int work(int how, int ms, IntPtr back, IntPtr h);
    [System.Runtime.InteropServices.DllImport("kernel32", CharSet = System.Runtime.InteropServices.CharSet.Unicode)] static extern IntPtr LoadLibrary(string file);

    static string folder;
    readonly System.Reflection.MethodInfo addOn;

    Window()
    {
        Text = "Hitchhound .NET program";
        StartPosition = System.Windows.Forms.FormStartPosition.Manual;
        SetBounds(60, 60, 600, 400);
        LoadLibrary(folder + "\\sleeper.dll");
        addOn = System.Reflection.Assembly.LoadFrom(folder + "\\NetAddOn.dll").GetType("Work").GetMethod("Sleep");
        Console.WriteLine("{0} {1} {2}", Handle.ToInt64(), GetCurrentThreadId(), Process.GetCurrentProcess().Id);
    }

    protected override void WndProc(ref System.Windows.Forms.Message m)
    {
        if (m.Msg == 0x8003)
        {
            // As in whole.rs.
            for (int i = 0; i < 12 && GetForegroundWindow() != Handle; i++)
            {
                TopMost = true;
                SetCursorPos(200, 250);
                mouse_event(2, 0, 0, 0, UIntPtr.Zero);
                mouse_event(4, 0, 0, 0, UIntPtr.Zero);
                int them = GetWindowThreadProcessId(GetForegroundWindow(), IntPtr.Zero);
                AttachThreadInput(GetCurrentThreadId(), them, true);
                BringWindowToTop(Handle);
                SetForegroundWindow(Handle);
                AttachThreadInput(GetCurrentThreadId(), them, false);
                SetForegroundWindow(Handle);
                System.Windows.Forms.Application.DoEvents();
                Thread.Sleep(60);
            }
        }
        // Alt opens no menu.
        if (m.Msg == 0x112 && ((int)m.WParam & 0xfff0) == 0xf100) return;
        if (m.Msg != 0x8001) { base.WndProc(ref m); return; }
        int ms = (int)m.LParam;
        long from = Stopwatch.GetTimestamp();
        try
        {
            Act((int)m.WParam, ms);
            Console.WriteLine("{0} {1}", from, Stopwatch.GetTimestamp());
        }
        catch (Exception e) { Console.WriteLine(e.GetType() + ": " + e.Message); }
    }

    void Act(int what, int ms)
    {
        switch (what)
        {
            case 100: Work.Sleep(ms); break;
            case 101: Work.Compute(ms); break;
            case 102: work(1, ms, IntPtr.Zero, IntPtr.Zero); break;
            case 103: addOn.Invoke(null, new object[] { ms }); break;
            case 104: for (var t = Stopwatch.StartNew(); t.ElapsedMilliseconds < ms;) GC.Collect(); break;
        }
    }

    [STAThread]
    static void Main(string[] a)
    {
        folder = a[0];
        System.Windows.Forms.Application.Run(new Window());
    }
}
#endif
