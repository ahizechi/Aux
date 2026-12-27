# e2e: the driver the tests use to run and read the real Aux.
#
# Everything the tests start runs on a desktop of its own (CreateDesktop), which is never shown:
# the flyout can't appear on the user's screen or take the focus from what they are doing, and
# the test copies never touch the real taskbar. That desktop has a stand-in taskbar (a window of
# Explorer's class Shell_TrayWnd with buttons, a notification area and the full-width content
# layer of Windows 11) for the widget tests, made and changed on request.
#
# The flyout is read the way a screen reader does: its Microsoft Active Accessibility object
# (names, roles, states and values of every drawn control), with controls pressed by their
# default action. Keys, the wheel and the widget's mouse input go to the windows as messages.
#
# One command per line on stdin; one JSON line back on stdout. Lines with "log" (a test copy's
# stderr) or "exit" (a test copy ended) can come at any time.
#   launch EXE<TAB>ARGS<TAB>K=V... | kill PID | mains | attach PID | show [again] | hide | tree | press ID
#   focus ID | key VK | wheel NOTCHES | pixels X,Y... | quit | credread|credwrite|creddelete TARGET [VALUE]
#   taskbar | notaskbar | taskbar-restart | band PID | bandtree PID | bandpress PID ID | cover | detach PID | drag PID DX
#   combo MODS VK [sys] [repeat] [hold] | hotkey ID MODS VK | hotkey-free|hotkey-hold|hotkey-drop MODS VK | killfocus
#   click PID AT | rclick PID | menu-pick | fileversion PATH | screen
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies Accessibility -TypeDefinition @'
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Accessibility;
using Microsoft.Win32.SafeHandles;

public static class AuxDriver {
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktopW(string name, IntPtr dev, IntPtr mode, uint flags, uint access, IntPtr sa);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetThreadDesktop(IntPtr desk);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr SetParent(IntPtr h, IntPtr parent);
    [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern IntPtr ChildWindowFromPointEx(IntPtr parent, POINT p, uint flags);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterWindowMessageW(string name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateWindowExW(uint ex, string cls, string title, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr param);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern ushort RegisterClassExW(ref WNDCLASSEX c);
    [DllImport("user32.dll")] static extern IntPtr DefWindowProcW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern int GetMessageW(out MSG m, IntPtr h, uint min, uint max);
    [DllImport("user32.dll")] static extern bool TranslateMessage(ref MSG m);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG m);
    [DllImport("user32.dll")] static extern bool PostThreadMessageW(uint tid, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuStringW(IntPtr menu, uint item, StringBuilder text, int max, uint flags);
    [DllImport("oleacc.dll")] static extern int AccessibleObjectFromWindow(IntPtr h, uint id, ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out object o);
    [DllImport("oleacc.dll")] static extern int AccessibleChildren(IAccessible parent, int start, int count, [Out] object[] children, out int obtained);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandleW(string name);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool CreatePipe(out IntPtr read, out IntPtr write, ref SECURITY_ATTRIBUTES sa, uint size);
    [DllImport("kernel32.dll")] static extern bool SetHandleInformation(IntPtr h, uint mask, uint flags);
    [DllImport("kernel32.dll")] static extern IntPtr GetStdHandle(int which);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr h, out uint code);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr h, uint code);

    [DllImport("user32.dll", SetLastError = true)] static extern bool RegisterHotKey(IntPtr h, int id, uint mods, uint vk);
    [DllImport("user32.dll", SetLastError = true)] static extern bool UnregisterHotKey(IntPtr h, int id);
    [DllImport("user32.dll", SetLastError = true)] static extern bool AttachThreadInput(uint from, uint to, bool attach);
    [DllImport("user32.dll")] static extern bool SetKeyboardState(byte[] keys);

    struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)]
    struct GUITHREADINFO { public int size, flags; public IntPtr active, focus, capture, menuOwner, moveSize, caret; public RECT caretRect; }
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GUITHREADINFO info);
    [DllImport("user32.dll")] static extern IntPtr SetCapture(IntPtr h);
    [DllImport("user32.dll")] static extern bool ReleaseCapture();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetPropW(IntPtr h, string name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool SetPropW(IntPtr h, string name, IntPtr value);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr RemovePropW(IntPtr h, string name);
    struct POINT { public int X, Y; public POINT(int x, int y) { X = x; Y = y; } }
    struct MSG { public IntPtr hwnd; public uint message; public IntPtr wParam, lParam; public uint time; public int x, y, priv; }
    delegate bool EnumProc(IntPtr h, IntPtr l);
    delegate IntPtr WndProc(IntPtr h, uint m, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct WNDCLASSEX {
        public uint cbSize, style; public WndProc lpfnWndProc; public int cbClsExtra, cbWndExtra;
        public IntPtr hInstance, hIcon, hCursor, hbrBackground; public string lpszMenuName, lpszClassName; public IntPtr hIconSm;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO {
        public int cb; public string lpReserved, lpDesktop, lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }
    struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public uint dwProcessId, dwThreadId; }
    struct SECURITY_ATTRIBUTES { public int nLength; public IntPtr lpSecurityDescriptor; public bool bInheritHandle; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct CREDENTIAL {
        public uint Flags, Type; public string TargetName, Comment; public long LastWritten;
        public uint CredentialBlobSize; public IntPtr CredentialBlob; public uint Persist, AttributeCount;
        public IntPtr Attributes; public string TargetAlias, UserName;
    }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CredReadW(string target, uint type, uint flags, out IntPtr cred);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CredWriteW(ref CREDENTIAL cred, uint flags);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CredDeleteW(string target, uint type, uint flags);
    [DllImport("advapi32.dll")] static extern void CredFree(IntPtr p);

    const uint WM_APP = 0x8000, WM_SHOW = WM_APP + 4, WM_MEDIAKEY = WM_APP + 5, WM_QUIT_APP = WM_APP + 7, WM_ACCESS_FOCUS = WM_APP + 10, WM_COLOUR = WM_APP + 11, WM_RUN = WM_APP + 99;
    const uint WM_CLOSE = 0x0010, WM_KEYDOWN = 0x0100, WM_KEYUP = 0x0101, WM_CHAR = 0x0102, WM_SYSKEYDOWN = 0x0104, WM_SYSKEYUP = 0x0105, WM_KILLFOCUS = 0x0008, WM_HOTKEY = 0x0312, WM_MOUSEMOVE = 0x0200, WM_LBUTTONDOWN = 0x0201, WM_LBUTTONUP = 0x0202;
    const uint WM_RBUTTONUP = 0x0205, WM_MOUSEWHEEL = 0x020A, MN_GETHMENU = 0x01E1, OBJID_CLIENT = 0xFFFFFFFC;
    const uint WS_POPUP = 0x80000000, WS_CHILD = 0x40000000, WS_VISIBLE = 0x10000000, WS_CLIPSIBLINGS = 0x04000000;
    const uint SWP_NOSIZE = 1, SWP_NOMOVE = 2, SWP_NOACTIVATE = 0x10;
    const int TASKBAR_H = 48, NOTIFY_W = 260, BUTTON_W = 44, BUTTONS = 6;

    static IntPtr desk, main, panel;
    static readonly object outLock = new object();
    static readonly BlockingCollection<string> inbox = new BlockingCollection<string>();
    static Thread worker;
    // Test copies started here, and every Aux seen on the test desktop (an updated copy, say).
    static readonly Dictionary<uint, IntPtr> started = new Dictionary<uint, IntPtr>();
    static readonly HashSet<uint> known = new HashSet<uint>();

    // ---- Start-up and output ------------------------------------------------------------------

    public static void Emit(string json) { lock (outLock) { Console.Out.WriteLine(json); Console.Out.Flush(); } }

    /// Makes the test desktop and the thread that works on it. The driver's own stdin and stdout
    /// aren't handed down to the test copies, so they end when the driver does.
    public static void Start() {
        foreach (int i in new[] { -10, -11, -12 }) SetHandleInformation(GetStdHandle(i), 1, 0);
        string name = "aux-e2e-" + Process.GetCurrentProcess().Id;
        desk = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero); // GENERIC_ALL
        if (desk == IntPtr.Zero) throw new Exception("CreateDesktop failed: " + Marshal.GetLastWin32Error());
        deskName = name;
        worker = new Thread(Work) { IsBackground = true };
        worker.SetApartmentState(ApartmentState.MTA);
        worker.Start();
    }
    static string deskName;

    // The driver's threads see pixels as Aux does (per-monitor DPI aware), not scaled ones.
    static readonly IntPtr PER_MONITOR_AWARE_V2 = (IntPtr)(-4);

    static void Work() {
        SetThreadDpiAwarenessContext(PER_MONITOR_AWARE_V2);
        if (!SetThreadDesktop(desk)) { Emit("{\"error\":\"SetThreadDesktop failed: " + Marshal.GetLastWin32Error() + "\"}"); return; }
        Emit("{\"ready\":true,\"desktop\":" + Q(deskName) + "}");
        foreach (string line in inbox.GetConsumingEnumerable()) {
            string output;
            try { output = Run(line); }
            catch (Exception e) { output = "{\"error\":" + Q((e.InnerException ?? e).Message) + "}"; }
            Emit(output);
        }
    }

    /// One line from the tests. `screen` looks at the user's own desktop, so it is answered from
    /// this (the first) thread, which stays there; the rest go to the test desktop's thread.
    public static void Feed(string line) {
        if (line.Trim() == "screen") { Emit(Screen()); return; }
        inbox.Add(line);
    }

    public static void Finish() {
        inbox.CompleteAdding();
        worker.Join(5000);
        lock (started) foreach (var p in started.Values) TerminateProcess(p, 1);
    }

    // ---- Helpers ------------------------------------------------------------------------------

    static uint Pid(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }

    static IntPtr Find(string cls, uint pid) {
        IntPtr h = IntPtr.Zero;
        while (true) {
            h = FindWindowExW(IntPtr.Zero, h, cls, null);
            if (h == IntPtr.Zero || Pid(h) == pid) return h;
        }
    }

    static string Q(string s) {
        if (s == null) return "null";
        var b = new StringBuilder("\"");
        foreach (char c in s) {
            if (c == '"' || c == '\\') b.Append('\\').Append(c);
            else if (c < 0x20 || c > 0x7e) b.AppendFormat("\\u{0:x4}", (int)c);
            else b.Append(c);
        }
        return b.Append('"').ToString();
    }

    static string B(bool v) { return v ? "true" : "false"; }
    static string Try(Func<string> f) { try { return f(); } catch { return null; } }
    static IntPtr L(int x, int y) { return (IntPtr)(((y & 0xFFFF) << 16) | (x & 0xFFFF)); }

    static IntPtr Send(IntPtr h, uint m, IntPtr w, IntPtr l) {
        IntPtr r;
        if (SendMessageTimeoutW(h, m, w, l, 2, 5000, out r) == IntPtr.Zero) throw new Exception("the window didn't answer message 0x" + m.ToString("x")); // SMTO_ABORTIFHUNG
        return r;
    }

    static IAccessible Root() { return Root(panel); }
    static IAccessible Root(IntPtr window) {
        Guid iid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
        object o;
        int hr = AccessibleObjectFromWindow(window, OBJID_CLIENT, ref iid, out o);
        if (hr != 0) throw new Exception("no accessible object (0x" + hr.ToString("x") + ")");
        return (IAccessible)o;
    }

    /// A window's accessible object and its controls.
    static string Tree(IAccessible root) {
        int n = root.accChildCount;
        object[] kids = new object[n];
        int got = 0;
        if (n > 0) AccessibleChildren(root, 0, n, kids, out got);
        var b = new StringBuilder("{\"visible\":true,\"name\":" + Q(Try(() => root.get_accName(0))) + ",\"status\":" + Q(Try(() => root.get_accDescription(0))) + ",\"controls\":[");
        for (int i = 0; i < got; i++) {
            if (!(kids[i] is int)) continue;
            int id = (int)kids[i];
            if (i > 0) b.Append(',');
            string state = Try(() => Convert.ToString(root.get_accState(id)));
            string role = Try(() => Convert.ToString(root.get_accRole(id)));
            b.Append("{\"id\":" + id + ",\"name\":" + Q(Try(() => root.get_accName(id))) + ",\"role\":" + (role ?? "0") +
                ",\"state\":" + (state ?? "0") + ",\"value\":" + Q(Try(() => root.get_accValue(id))) + "}");
        }
        return b.Append("]}").ToString();
    }

    static bool WaitVisible(bool want, int ms) {
        for (int t = 0; t < ms; t += 25) { if (IsWindowVisible(panel) == want) return true; Thread.Sleep(25); }
        return IsWindowVisible(panel) == want;
    }

    // ---- Test copies --------------------------------------------------------------------------

    /// Starts EXE on the test desktop with the driver's environment (less any AUX_ variable)
    /// and the given K=V pairs. Its stderr comes back as "log" lines and its end as "exit".
    static string Launch(string[] f) {
        string exe = f[1], args = f.Length > 2 ? f[2] : "";
        var env = new SortedDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (System.Collections.DictionaryEntry e in Environment.GetEnvironmentVariables()) {
            string k = (string)e.Key;
            if (!k.StartsWith("AUX_", StringComparison.OrdinalIgnoreCase)) env[k] = (string)e.Value;
        }
        for (int i = 3; i < f.Length; i++) { int eq = f[i].IndexOf('='); if (eq > 0) env[f[i].Substring(0, eq)] = f[i].Substring(eq + 1); }
        var block = new StringBuilder();
        foreach (var kv in env) block.Append(kv.Key).Append('=').Append(kv.Value).Append('\0');
        block.Append('\0');

        var sa = new SECURITY_ATTRIBUTES { nLength = Marshal.SizeOf(typeof(SECURITY_ATTRIBUTES)), bInheritHandle = true };
        IntPtr read, write;
        if (!CreatePipe(out read, out write, ref sa, 0)) throw new Exception("CreatePipe failed");
        SetHandleInformation(read, 1, 0);
        var si = new STARTUPINFO { cb = Marshal.SizeOf(typeof(STARTUPINFO)), lpDesktop = "WinSta0\\" + deskName, dwFlags = 0x100, hStdError = write };
        PROCESS_INFORMATION pi;
        IntPtr envp = Marshal.StringToHGlobalUni(block.ToString());
        bool ok;
        try {
            ok = CreateProcessW(null, new StringBuilder("\"" + exe + "\" " + args), IntPtr.Zero, IntPtr.Zero, true,
                0x400 | 0x08000000, envp, null, ref si, out pi); // CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW
        } finally { Marshal.FreeHGlobal(envp); CloseHandle(write); }
        if (!ok) { CloseHandle(read); throw new Exception("couldn't start " + exe + " (" + Marshal.GetLastWin32Error() + ")"); }
        CloseHandle(pi.hThread);
        uint pid = pi.dwProcessId;
        IntPtr proc = pi.hProcess;
        lock (started) { started[pid] = proc; known.Add(pid); }
        var reader = new StreamReader(new FileStream(new SafeFileHandle(read, true), FileAccess.Read, 4096, false), new UTF8Encoding(false));
        new Thread(() => {
            try { string l; while ((l = reader.ReadLine()) != null) Emit("{\"log\":" + pid + ",\"line\":" + Q(l) + "}"); } catch { }
        }) { IsBackground = true }.Start();
        new Thread(() => {
            WaitForSingleObject(proc, 0xFFFFFFFF);
            uint code; GetExitCodeProcess(proc, out code);
            lock (started) started.Remove(pid);
            CloseHandle(proc);
            Emit("{\"exit\":" + pid + ",\"code\":" + code + "}");
        }) { IsBackground = true }.Start();
        return "{\"pid\":" + pid + "}";
    }

    /// The process ids of every Aux on the test desktop.
    static string Mains() {
        var b = new StringBuilder("{\"pids\":[");
        IntPtr h = IntPtr.Zero; bool first = true;
        while ((h = FindWindowExW(IntPtr.Zero, h, "AuxMain", null)) != IntPtr.Zero) {
            uint p = Pid(h);
            lock (started) known.Add(p);
            b.Append(first ? "" : ",").Append(p); first = false;
        }
        return b.Append("]}").ToString();
    }

    /// What the user's own desktop shows of the tests: whether a test copy has the focus, and
    /// how many of its windows are visible there. Both are 0 unless a test copy got out.
    static string Screen() {
        HashSet<uint> ours;
        lock (started) ours = new HashSet<uint>(known);
        uint fg = Pid(GetForegroundWindow());
        int shown = 0;
        EnumWindows((h, l) => { if (IsWindowVisible(h) && ours.Contains(Pid(h))) shown++; return true; }, IntPtr.Zero);
        return "{\"focus\":" + B(ours.Contains(fg)) + ",\"windows\":" + shown + "}";
    }

    // ---- The stand-in taskbar -----------------------------------------------------------------

    // Its windows belong to a thread of their own that keeps answering messages: Aux asks the
    // taskbar for its UI Automation tree from another thread at any time.
    static Thread shell;
    static uint shellTid;
    static readonly ConcurrentQueue<Action> jobs = new ConcurrentQueue<Action>();
    static readonly WndProc defProc = (h, m, w, l) => DefWindowProcW(h, m, w, l);
    static IntPtr tray, layer, notify;
    static readonly List<IntPtr> buttons = new List<IntPtr>();

    static T OnShell<T>(Func<T> f) {
        if (shell == null) {
            var ready = new ManualResetEventSlim();
            shell = new Thread(() => {
                SetThreadDpiAwarenessContext(PER_MONITOR_AWARE_V2);
                SetThreadDesktop(desk);
                shellTid = GetCurrentThreadId();
                IntPtr inst = GetModuleHandleW(null);
                foreach (string cls in new[] { "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "TrayNotifyWnd", "Windows.UI.Composition.DesktopWindowContentBridge" }) {
                    var c = new WNDCLASSEX { cbSize = (uint)Marshal.SizeOf(typeof(WNDCLASSEX)), lpfnWndProc = defProc, hInstance = inst, lpszClassName = cls };
                    RegisterClassExW(ref c);
                }
                MSG m;
                GetMessageW(out m, IntPtr.Zero, 0, 0); // the first call makes the queue: a poke ends it
                ready.Set();
                do {
                    if (m.hwnd == IntPtr.Zero && m.message == WM_RUN) { Action a; while (jobs.TryDequeue(out a)) a(); continue; }
                    TranslateMessage(ref m); DispatchMessageW(ref m);
                } while (GetMessageW(out m, IntPtr.Zero, 0, 0) > 0);
            }) { IsBackground = true };
            shell.SetApartmentState(ApartmentState.MTA);
            shell.Start();
            // The thread has no queue until its first GetMessage; poke it until it answers.
            while (!ready.IsSet) { Thread.Sleep(10); PostThreadMessageW(shellTid, 0, IntPtr.Zero, IntPtr.Zero); }
        }
        T r = default(T); Exception err = null;
        var done = new ManualResetEventSlim();
        jobs.Enqueue(() => { try { r = f(); } catch (Exception e) { err = e; } done.Set(); });
        PostThreadMessageW(shellTid, WM_RUN, IntPtr.Zero, IntPtr.Zero);
        if (!done.Wait(10000)) throw new Exception("the stand-in taskbar didn't answer");
        if (err != null) throw err;
        return r;
    }

    /// A taskbar along the bottom of the screen, as on Windows 11: the full-width content layer
    /// at the back, a row of buttons in the middle and the notification area on the right.
    static IntPtr MakeTaskbar() {
        IntPtr inst = GetModuleHandleW(null);
        int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
        IntPtr t = CreateWindowExW(0x80, "Shell_TrayWnd", "", WS_POPUP | WS_VISIBLE, 0, h - TASKBAR_H, w, TASKBAR_H, IntPtr.Zero, IntPtr.Zero, inst, IntPtr.Zero); // WS_EX_TOOLWINDOW
        if (t == IntPtr.Zero) throw new Exception("couldn't make the stand-in taskbar (" + Marshal.GetLastWin32Error() + ")");
        layer = CreateWindowExW(0, "Windows.UI.Composition.DesktopWindowContentBridge", "", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, w, TASKBAR_H, t, IntPtr.Zero, inst, IntPtr.Zero);
        buttons.Clear();
        int x0 = w / 2 - BUTTONS * BUTTON_W / 2;
        for (int i = 0; i < BUTTONS; i++)
            buttons.Add(CreateWindowExW(0, "BUTTON", "App " + (i + 1), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, x0 + i * BUTTON_W, 0, BUTTON_W, TASKBAR_H, t, IntPtr.Zero, inst, IntPtr.Zero));
        notify = CreateWindowExW(0, "TrayNotifyWnd", "", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, w - NOTIFY_W, 0, NOTIFY_W, TASKBAR_H, t, IntPtr.Zero, inst, IntPtr.Zero);
        SetWindowPos(layer, (IntPtr)1, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); // HWND_BOTTOM
        return t;
    }

    /// Another display's taskbar, as Windows makes it: buttons in the middle and, in place of the
    /// notification area, a clock that is only a button near the right edge.
    static IntPtr tray2;
    static readonly List<IntPtr> buttons2 = new List<IntPtr>();
    delegate bool MonitorProc(IntPtr m, IntPtr dc, ref RECT r, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonitorProc f, IntPtr l);

    static string MakeSecondTaskbar() {
        var at = new RECT(); bool found = false;
        EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr m, IntPtr dc, ref RECT r, IntPtr l) => {
            if (!found && (r.L != 0 || r.T != 0)) { at = r; found = true; } // the main one is at 0, 0
            return true;
        }, IntPtr.Zero);
        if (!found) return "{\"display\":false}";
        if (tray2 != IntPtr.Zero) DestroyWindow(tray2);
        IntPtr inst = GetModuleHandleW(null);
        int w = at.R - at.L;
        tray2 = CreateWindowExW(0x80, "Shell_SecondaryTrayWnd", "", WS_POPUP | WS_VISIBLE, at.L, at.B - TASKBAR_H, w, TASKBAR_H, IntPtr.Zero, IntPtr.Zero, inst, IntPtr.Zero);
        if (tray2 == IntPtr.Zero) throw new Exception("couldn't make the second taskbar (" + Marshal.GetLastWin32Error() + ")");
        IntPtr back = CreateWindowExW(0, "Windows.UI.Composition.DesktopWindowContentBridge", "", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, w, TASKBAR_H, tray2, IntPtr.Zero, inst, IntPtr.Zero);
        buttons2.Clear();
        int x0 = w / 2 - BUTTONS * BUTTON_W / 2;
        for (int i = 0; i <= BUTTONS; i++) {
            bool clock = i == BUTTONS;
            buttons2.Add(CreateWindowExW(0, "BUTTON", clock ? "Clock" : "App " + (i + 1), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, clock ? w - 78 : x0 + i * BUTTON_W, 0, clock ? 70 : BUTTON_W, TASKBAR_H, tray2, IntPtr.Zero, inst, IntPtr.Zero));
        }
        SetWindowPos(back, (IntPtr)1, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        var b = new StringBuilder("{\"display\":true,\"screen\":[" + at.L + "," + at.T + "," + at.R + "," + at.B + "],\"width\":" + w + ",\"buttons\":[");
        for (int i = 0; i < buttons2.Count; i++) b.Append(i > 0 ? "," : "").Append(Span(buttons2[i], tray2));
        return b.Append("]}").ToString();
    }

    static string Span(IntPtr h) { return Span(h, tray); }
    static string Span(IntPtr h, IntPtr bar) {
        RECT r; GetWindowRect(h, out r);
        var a = new POINT(r.L, r.T); ScreenToClient(bar, ref a);
        return "[" + a.X + "," + (a.X + r.R - r.L) + "]";
    }

    /// The taskbar's layout, in its own pixels: its width, its buttons and its notification area.
    static string TaskbarInfo() {
        var b = new StringBuilder("{\"width\":" + GetSystemMetrics(0) + ",\"buttons\":[");
        for (int i = 0; i < buttons.Count; i++) b.Append(i > 0 ? "," : "").Append(Span(buttons[i]));
        return b.Append("],\"notify\":" + Span(notify) + "}").ToString();
    }

    static IntPtr Band(uint pid) {
        foreach (IntPtr bar in new[] { tray, tray2 }) if (bar != IntPtr.Zero && IsWindow(bar)) {
            IntPtr c = IntPtr.Zero;
            while ((c = FindWindowExW(bar, c, "AuxBand", null)) != IntPtr.Zero) if (Pid(c) == pid) return c;
        }
        return Find("AuxBand", pid);
    }

    static IntPtr MustBand(uint pid) {
        IntPtr b = Band(pid);
        if (b == IntPtr.Zero) throw new Exception("Aux " + pid + " has no widget");
        return b;
    }

    /// Where the widget is and whether the pointer can reach it: `top` is whether it is the
    /// taskbar's front window at its own centre, `hits` how many of 16 points across its chip
    /// find it (a fully transparent pixel passes the click to the window beneath).
    static string BandInfo(uint pid) {
        IntPtr b = Band(pid);
        if (b == IntPtr.Zero) return "{\"found\":false}";
        RECT r; GetWindowRect(b, out r);
        IntPtr bar = GetParent(b);
        bool inTaskbar = bar != IntPtr.Zero && (bar == tray || bar == tray2);
        bool visible = IsWindowVisible(b);
        var s = new StringBuilder("{\"found\":true,\"inTaskbar\":" + B(inTaskbar) + ",\"display\":" + (!inTaskbar ? 0 : bar == tray ? 1 : 2) + ",\"visible\":" + B(visible) +
            ",\"screen\":[" + r.L + "," + r.T + "," + r.R + "," + r.B + "]");
        if (inTaskbar) {
            var a = new POINT(r.L, r.T); ScreenToClient(bar, ref a);
            var mid = new POINT(a.X + (r.R - r.L) / 2, a.Y + (r.B - r.T) / 2);
            bool top = ChildWindowFromPointEx(bar, mid, 1) == b; // CWP_SKIPINVISIBLE
            // Across the chip: the 4-unit margin on each side (room for the drag shadow) is
            // see-through, and clicks there go to the taskbar.
            int inset = (int)Math.Ceiling(4 * GetDpiForWindow(b) / 96.0) + 1, hits = 0;
            for (int i = 0; i < 16; i++) {
                int x = r.L + inset + (r.R - r.L - 2 * inset - 1) * i / 15;
                if (Pid(WindowFromPoint(new POINT(x, (r.T + r.B) / 2))) == pid) hits++;
            }
            s.Append(",\"left\":" + a.X + ",\"right\":" + (a.X + r.R - r.L) + ",\"top\":" + B(top) + ",\"hits\":" + hits);
        }
        return s.Append("}").ToString();
    }

    /// Waits until the widget has glided into place after a drag (it is marked as moving until then).
    static void Settled(IntPtr b) {
        for (int t = 0; GetPropW(b, "TaskbarWidgetMoving") != IntPtr.Zero; t += 5) {
            if (t > 3000) throw new Exception("the widget never settled after the drag");
            Thread.Sleep(5);
        }
    }

    /// Presses the widget in its middle and drags it `dx` pixels, a step at a time, the way the
    /// mouse would (each move in the widget's coordinates as it moves). `path` is its left edge in
    /// the taskbar after each step, while still held, and `held` whether it had the mouse to the
    /// end (without it, a real pointer that outruns the widget would drop it).
    static string Drag(uint pid, int dx) {
        IntPtr b = MustBand(pid);
        RECT r; GetWindowRect(b, out r);
        int y = (r.B - r.T) / 2, startX = (r.L + r.R) / 2;
        Send(b, WM_MOUSEMOVE, IntPtr.Zero, L(startX - r.L, y));
        Send(b, WM_LBUTTONDOWN, (IntPtr)1, L(startX - r.L, y));
        int x = 0;
        var path = new StringBuilder();
        for (int k = 1; k <= 24; k++) {
            GetWindowRect(b, out r);
            x = startX + dx * k / 24 - r.L;
            Send(b, WM_MOUSEMOVE, (IntPtr)1, L(x, y));
            GetWindowRect(b, out r);
            var a = new POINT(r.L, r.T); ScreenToClient(tray, ref a);
            path.Append(k > 1 ? "," : "").Append(a.X);
        }
        uint owner;
        var gui = new GUITHREADINFO(); gui.size = Marshal.SizeOf(typeof(GUITHREADINFO));
        bool held = GetGUIThreadInfo(GetWindowThreadProcessId(b, out owner), ref gui) && gui.capture == b;
        GetWindowRect(b, out r);
        Send(b, WM_LBUTTONUP, IntPtr.Zero, L(startX + dx - r.L, y));
        Settled(b);
        string info = BandInfo(pid);
        return info.Substring(0, info.Length - 1) + ",\"held\":" + B(held) + ",\"path\":[" + path + "]}";
    }

    /// Presses the widget in its middle and takes the pointer in a straight line to each of `points` on
    /// the screen, then lets go. `path` is [display, where the pointer is on the widget, 0 to 1] after
    /// each step, `held` whether it had the mouse at every one.
    static string DragTo(uint pid, int[] points) {
        IntPtr b = MustBand(pid);
        RECT r; GetWindowRect(b, out r);
        int px = (r.L + r.R) / 2, py = (r.T + r.B) / 2;
        Send(b, WM_MOUSEMOVE, IntPtr.Zero, L(px - r.L, py - r.T));
        Send(b, WM_LBUTTONDOWN, (IntPtr)1, L(px - r.L, py - r.T));
        var path = new StringBuilder(); bool held = true;
        for (int i = 0; i + 1 < points.Length; i += 2) {
            int x0 = px, y0 = py;
            for (int k = 1; k <= 12; k++) {
                GetWindowRect(b, out r);
                px = x0 + (points[i] - x0) * k / 12; py = y0 + (points[i + 1] - y0) * k / 12;
                Send(b, WM_MOUSEMOVE, (IntPtr)1, L(px - r.L, py - r.T));
                GetWindowRect(b, out r);
                path.Append(path.Length > 0 ? "," : "").Append("[" + (GetParent(b) == tray2 ? 2 : 1) + "," + ((px - r.L) / (double)(r.R - r.L)).ToString("0.000", System.Globalization.CultureInfo.InvariantCulture) + "]");
                uint owner; var gui = new GUITHREADINFO(); gui.size = Marshal.SizeOf(typeof(GUITHREADINFO));
                held &= GetGUIThreadInfo(GetWindowThreadProcessId(b, out owner), ref gui) && gui.capture == b;
            }
        }
        GetWindowRect(b, out r);
        Send(b, WM_LBUTTONUP, IntPtr.Zero, L(px - r.L, py - r.T));
        Settled(b);
        string info = BandInfo(pid);
        return info.Substring(0, info.Length - 1) + ",\"held\":" + B(held) + ",\"path\":[" + path + "]}";
    }

    /// Presses the widget in its middle and takes the pointer through `offsets` (pixels from there),
    /// then lets go, or with `lost` keeps moving with the button up and no release, as when Windows
    /// swallowed it. `path` is as in Drag, `ms` how long Aux took over each move.
    static string DragPath(uint pid, int[] offsets, bool lost, bool rclick) {
        IntPtr b = MustBand(pid);
        RECT r; GetWindowRect(b, out r);
        int y = (r.B - r.T) / 2, startX = (r.L + r.R) / 2;
        Send(b, WM_MOUSEMOVE, IntPtr.Zero, L(startX - r.L, y));
        Send(b, WM_LBUTTONDOWN, (IntPtr)1, L(startX - r.L, y));
        var path = new StringBuilder(); var ms = new StringBuilder();
        for (int k = 0; k < offsets.Length; k++) {
            GetWindowRect(b, out r);
            bool up = lost && k == offsets.Length - 1;
            // A right-click halfway; posted, as a menu would hold this thread up.
            if (rclick && k == offsets.Length / 2) { PostMessageW(b, WM_RBUTTONUP, IntPtr.Zero, L(startX - r.L, y)); Thread.Sleep(200); }
            var sw = Stopwatch.StartNew();
            Send(b, WM_MOUSEMOVE, (IntPtr)(up ? 0 : 1), L(startX + offsets[k] - r.L, y));
            ms.Append(k > 0 ? "," : "").Append(sw.Elapsed.TotalMilliseconds.ToString("0.000", System.Globalization.CultureInfo.InvariantCulture));
            GetWindowRect(b, out r);
            var a = new POINT(r.L, r.T); ScreenToClient(tray, ref a);
            path.Append(k > 0 ? "," : "").Append(a.X);
        }
        uint owner;
        var gui = new GUITHREADINFO(); gui.size = Marshal.SizeOf(typeof(GUITHREADINFO));
        bool held = GetGUIThreadInfo(GetWindowThreadProcessId(b, out owner), ref gui) && gui.capture == b;
        if (!lost) Send(b, WM_LBUTTONUP, IntPtr.Zero, L(startX + offsets[offsets.Length - 1] - r.L, y));
        Settled(b);
        string info = BandInfo(pid);
        IntPtr menu = Find("#32768", pid);
        return info.Substring(0, info.Length - 1) + ",\"menu\":" + B(menu != IntPtr.Zero && IsWindowVisible(menu)) + ",\"held\":" + B(held) + ",\"path\":[" + path + "],\"ms\":[" + ms + "]}";
    }

    /// Drags the widget by `dx` in one move and lets go. `glide` is every place it then passes, with
    /// the time (ms). With `caught` it is pressed again on the way, held still for 100 ms and moved 15
    /// pixels: `caught` is where it was at each of the three.
    static string Glide(uint pid, int dx, bool caught) {
        IntPtr b = MustBand(pid);
        RECT r; GetWindowRect(b, out r);
        int y = (r.B - r.T) / 2, half = (r.R - r.L) / 2, startX = r.L + half;
        Func<int> left = () => { RECT n; GetWindowRect(b, out n); var a = new POINT(n.L, n.T); ScreenToClient(tray, ref a); return a.X; };
        Send(b, WM_LBUTTONDOWN, (IntPtr)1, L(half, y));
        Send(b, WM_MOUSEMOVE, (IntPtr)1, L(half + dx, y));
        Send(b, WM_LBUTTONUP, IntPtr.Zero, L(half, y));
        var glide = new StringBuilder(); var at = "";
        var sw = Stopwatch.StartNew();
        int last = int.MinValue;
        while (GetPropW(b, "TaskbarWidgetMoving") != IntPtr.Zero && sw.ElapsedMilliseconds < 3000) {
            int x = left();
            if (x != last) glide.Append(glide.Length > 0 ? "," : "").Append("[" + sw.ElapsedMilliseconds + "," + x + "]");
            last = x;
            if (caught && sw.ElapsedMilliseconds >= 40) {
                Send(b, WM_LBUTTONDOWN, (IntPtr)1, L(half, y));
                at = left().ToString();
                Thread.Sleep(100);
                at += "," + left();
                Send(b, WM_MOUSEMOVE, (IntPtr)1, L(half + 15, y));
                at += "," + left();
                Send(b, WM_LBUTTONUP, IntPtr.Zero, L(half, y));
                caught = false;
            }
            Thread.Sleep(1);
        }
        string info = BandInfo(pid);
        return info.Substring(0, info.Length - 1) + ",\"glide\":[" + glide + "],\"caught\":[" + at + "]}";
    }

    // Another program's widget in the taskbar. `how`: "hold" gives it the mouse, as while it is
    // dragged; "moving" marks it as gliding into place after that.
    static IntPtr neighbour;
    static string Neighbour(int left, int width, string how) {
        return OnShell(() => {
            if (!IsWindow(neighbour))
                neighbour = CreateWindowExW(0, "BUTTON", "Neighbour", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, left, 0, width, TASKBAR_H, tray, IntPtr.Zero, GetModuleHandleW(null), IntPtr.Zero);
            SetWindowPos(neighbour, IntPtr.Zero, left, 0, width, TASKBAR_H, SWP_NOACTIVATE); // to the front
            if (how == "hold") SetCapture(neighbour); else ReleaseCapture();
            if (how == "moving") SetPropW(neighbour, "TaskbarWidgetMoving", (IntPtr)1); else RemovePropW(neighbour, "TaskbarWidgetMoving");
            return NeighbourInfo();
        });
    }

    /// Where it is, and whether it is still the taskbar's front window.
    static string NeighbourInfo() {
        return "{\"span\":" + Span(neighbour) + ",\"front\":" + B(FindWindowExW(tray, IntPtr.Zero, null, null) == neighbour) + "}";
    }

    /// Clicks the widget `at` layout units from its left edge, or from its right edge when negative.
    static string Click(uint pid, double at) {
        IntPtr b = MustBand(pid);
        RECT r; GetWindowRect(b, out r);
        double scale = GetDpiForWindow(b) / 96.0;
        int x = (int)Math.Round(at >= 0 ? at * scale : (r.R - r.L) + at * scale), y = (r.B - r.T) / 2;
        Send(b, WM_MOUSEMOVE, IntPtr.Zero, L(x, y));
        Send(b, WM_LBUTTONDOWN, (IntPtr)1, L(x, y));
        Send(b, WM_LBUTTONUP, IntPtr.Zero, L(x, y));
        return "{\"ok\":true}";
    }

    /// Right-clicks the widget and reads the menu it opens.
    static string RightClick(uint pid) {
        IntPtr b = MustBand(pid);
        RECT r; GetWindowRect(b, out r);
        PostMessageW(b, WM_RBUTTONUP, IntPtr.Zero, L((r.R - r.L) / 2, (r.B - r.T) / 2));
        for (int t = 0; t < 3000; t += 50) {
            IntPtr m = Find("#32768", pid);
            if (m != IntPtr.Zero && IsWindowVisible(m)) {
                IntPtr menu = Send(m, MN_GETHMENU, IntPtr.Zero, IntPtr.Zero);
                var s = new StringBuilder("{\"items\":[");
                int n = GetMenuItemCount(menu);
                for (int i = 0; i < n; i++) {
                    var text = new StringBuilder(128);
                    GetMenuStringW(menu, (uint)i, text, 128, 0x400); // MF_BYPOSITION
                    s.Append(i > 0 ? "," : "").Append(Q(text.ToString()));
                }
                return s.Append("]}").ToString();
            }
            Thread.Sleep(50);
        }
        return "{\"items\":null}";
    }

    // ---- Hot keys -----------------------------------------------------------------------------

    /// Presses a key in the flyout with modifiers held (MOD_ bits: Alt 1, Ctrl 2, Shift 4, Win 8). Aux
    /// asks Windows which are down, so its thread and this one share a keyboard state for the moment;
    /// the real keyboard isn't touched. All are let go after, unless it is to `hold`.
    static string Combo(uint mods, int vk, bool sys, bool repeat, bool hold) {
        uint pid, thread = GetWindowThreadProcessId(panel, out pid), me = GetCurrentThreadId();
        if (!AttachThreadInput(me, thread, true)) throw new Exception("couldn't share Aux's keyboard state (" + Marshal.GetLastWin32Error() + ")");
        try {
            var keys = new byte[256];
            if ((mods & 1) != 0) keys[0x12] = keys[0xA4] = 0x80;
            if ((mods & 2) != 0) keys[0x11] = keys[0xA2] = 0x80;
            if ((mods & 4) != 0) keys[0x10] = keys[0xA0] = 0x80;
            if ((mods & 8) != 0) keys[0x5B] = 0x80;
            SetKeyboardState(keys);
            SendMessageW(panel, sys ? WM_SYSKEYDOWN : WM_KEYDOWN, (IntPtr)vk, (IntPtr)(repeat ? 1 << 30 : 0));
            if (hold) return "{\"ok\":true}";
            SetKeyboardState(new byte[256]);
            SendMessageW(panel, sys ? WM_SYSKEYUP : WM_KEYUP, (IntPtr)vk, IntPtr.Zero);
        } finally { SetKeyboardState(new byte[256]); AttachThreadInput(me, thread, false); }
        return "{\"ok\":true}";
    }

    /// Takes a hot key as another program would, on this thread, until `hotkey-drop` or the driver ends.
    /// Hot keys may reach past the test desktop, so only ones nobody presses: Ctrl+Alt+Shift+F13 to F24.
    static bool Hold(uint mods, uint vk) {
        if (mods != 7 || vk < 0x7C || vk > 0x87) throw new Exception("only Ctrl+Alt+Shift+F13 to F24 may be registered");
        return RegisterHotKey(IntPtr.Zero, (int)vk, mods, vk);
    }

    // ---- Commands -----------------------------------------------------------------------------

    public static string Run(string line) {
        line = line.Trim();
        if (line.StartsWith("launch\t")) return Launch(line.Split('\t'));
        string[] a = line.Split(new[] { ' ' }, 2);
        string cmd = a[0], arg = a.Length > 1 ? a[1] : "";
        string[] args = arg.Split(' ');
        switch (cmd) {
            case "kill": { IntPtr p; lock (started) started.TryGetValue(uint.Parse(arg), out p); if (p != IntPtr.Zero) TerminateProcess(p, 1); return "{\"ok\":true}"; }
            case "mains": return Mains();
            case "attach": {
                uint pid = uint.Parse(arg);
                main = Find("AuxMain", pid); panel = Find("AuxPanel", pid);
                return "{\"main\":" + B(main != IntPtr.Zero) + ",\"panel\":" + B(panel != IntPtr.Zero) + "}";
            }
            case "show":
                // "show again" asks an open flyout too, as starting a second copy does.
                if (args.Length > 0) SendMessageW(main, WM_SHOW, IntPtr.Zero, IntPtr.Zero);
                else if (!IsWindowVisible(panel)) PostMessageW(main, WM_SHOW, IntPtr.Zero, IntPtr.Zero);
                return "{\"visible\":" + B(WaitVisible(true, 3000)) + "}";
            case "hide":
                PostMessageW(panel, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
                return "{\"visible\":" + B(!WaitVisible(false, 3000)) + "}";
            case "tree": {
                if (!IsWindowVisible(panel)) return "{\"visible\":false}";
                return Tree(Root());
            }
            case "panelrect": { RECT at; GetWindowRect(panel, out at); return "{\"visible\":" + B(IsWindowVisible(panel)) + ",\"screen\":[" + at.L + "," + at.T + "," + at.R + "," + at.B + "]}"; }
            case "press": Root().accDoDefaultAction(int.Parse(arg)); return "{\"ok\":true}";
            case "focus": SendMessageW(panel, WM_ACCESS_FOCUS, (IntPtr)int.Parse(arg), IntPtr.Zero); return "{\"ok\":true}";
            case "key": SendMessageW(panel, WM_KEYDOWN, (IntPtr)int.Parse(arg), IntPtr.Zero); return "{\"ok\":true}";
            case "combo": return Combo(uint.Parse(args[0]), int.Parse(args[1]), Array.IndexOf(args, "sys") > 0, Array.IndexOf(args, "repeat") > 0, Array.IndexOf(args, "hold") > 0);
            // What Windows sends Aux when one of its hot keys is pressed, in any program.
            case "hotkey": SendMessageW(main, WM_HOTKEY, (IntPtr)int.Parse(args[0]), (IntPtr)(int.Parse(args[2]) << 16 | int.Parse(args[1]))); return "{\"ok\":true}";
            // Whether no program has it: Aux's own hot keys are found this way too.
            case "hotkey-free": { bool free = Hold(uint.Parse(args[0]), uint.Parse(args[1])); if (free) UnregisterHotKey(IntPtr.Zero, int.Parse(args[1])); return "{\"free\":" + B(free) + "}"; }
            case "hotkey-hold": if (!Hold(uint.Parse(args[0]), uint.Parse(args[1]))) throw new Exception("another program has it"); return "{\"ok\":true}";
            case "hotkey-drop": UnregisterHotKey(IntPtr.Zero, int.Parse(args[1])); return "{\"ok\":true}";
            case "killfocus": SendMessageW(panel, WM_KILLFOCUS, IntPtr.Zero, IntPtr.Zero); return "{\"ok\":true}";
            case "type":
                foreach (string unit in args) SendMessageW(panel, WM_CHAR, (IntPtr)Convert.ToInt32(unit, 16), IntPtr.Zero);
                return "{\"ok\":true}";
            case "mouse": {
                double k = GetDpiForWindow(panel) / 96.0;
                IntPtr[] at = Array.ConvertAll(args, point => { string[] xy = point.Split(','); return L((int)(int.Parse(xy[0]) * k), (int)(int.Parse(xy[1]) * k)); });
                SendMessageW(panel, WM_MOUSEMOVE, IntPtr.Zero, at[0]);
                SendMessageW(panel, WM_LBUTTONDOWN, (IntPtr)1, at[0]);
                for (int i = 1; i < at.Length; i++) SendMessageW(panel, WM_MOUSEMOVE, (IntPtr)1, at[i]);
                SendMessageW(panel, WM_LBUTTONUP, IntPtr.Zero, at[at.Length - 1]);
                return "{\"ok\":true}";
            }
            case "wheel": {
                RECT r; GetWindowRect(panel, out r);
                int x = (r.L + r.R) / 2, y = r.T + (r.B - r.T) / 3;
                int delta = Math.Max(-273, Math.Min(273, int.Parse(arg))) * 120; // a 16-bit field
                SendMessageW(panel, WM_MOUSEWHEEL, (IntPtr)((delta & 0xFFFF) << 16), L(x, y));
                return "{\"ok\":true}";
            }
            // The colours of the flyout at points given in layout units ("x,y x,y"), as [r, g, b], all
            // from one new frame. Aux tells them itself: nothing on this desktop has a picture to
            // capture, and a window DC would read the user's own screen.
            case "pixels": {
                double k = GetDpiForWindow(panel) / 96.0;
                bool fresh = true;
                return "{\"pixels\":[" + string.Join(",", Array.ConvertAll(args, point => {
                    string[] xy = point.Split(',');
                    long c = (long)SendMessageW(panel, WM_COLOUR, (IntPtr)(fresh ? 1 : 0), L((int)(int.Parse(xy[0]) * k), (int)(int.Parse(xy[1]) * k)));
                    if (c < 0) throw new Exception("the flyout has no colour at " + point);
                    fresh = false;
                    return "[" + (c >> 16 & 0xFF) + "," + (c >> 8 & 0xFF) + "," + (c & 0xFF) + "]";
                })) + "]}";
            }
            // The glass flyout's shadow, a window of its own: whether it shows, how far past the flyout it
            // reaches on each side, whether it is beneath the flyout, and whose window a click just
            // outside the flyout and one in its middle would reach ("flyout", "shadow" or "other").
            case "shadow": {
                IntPtr s = FindWindowExW(IntPtr.Zero, IntPtr.Zero, null, "Aux shadow");
                while (s != IntPtr.Zero && Pid(s) != Pid(panel)) s = FindWindowExW(IntPtr.Zero, s, null, "Aux shadow");
                if (s == IntPtr.Zero || !IsWindowVisible(s)) return "{\"visible\":false}";
                RECT f, r; GetWindowRect(panel, out f); GetWindowRect(s, out r);
                bool beneath = false; // FindWindowExW goes from the top window down
                for (IntPtr h = panel; h != IntPtr.Zero; h = FindWindowExW(IntPtr.Zero, h, null, null)) if (h == s) beneath = true;
                Func<int, int, string> at = (x, y) => { IntPtr h = WindowFromPoint(new POINT { X = x, Y = y }); return h == panel ? "\"flyout\"" : h == s ? "\"shadow\"" : "\"other\""; };
                return "{\"visible\":true,\"past\":[" + (f.L - r.L) + "," + (f.T - r.T) + "," + (r.R - f.R) + "," + (r.B - f.B) + "],\"beneath\":" + B(beneath) +
                    ",\"outside\":" + at(f.L - 4, (f.T + f.B) / 2) + ",\"inside\":" + at((f.L + f.R) / 2, (f.T + f.B) / 2) + "}";
            }
            // What Aux's keyboard hook posts for a media key (the hook itself needs a real key press).
            case "mediakey": PostMessageW(main, WM_MEDIAKEY, (IntPtr)int.Parse(arg), IntPtr.Zero); return "{\"ok\":true}";
            case "quit": PostMessageW(main, WM_QUIT_APP, IntPtr.Zero, IntPtr.Zero); return "{\"ok\":true}";
            // The test profile's sign-in in Credential Manager (generic credential, UTF-16 blob).
            case "credread": {
                IntPtr p;
                if (!CredReadW(arg, 1, 0, out p)) return "{\"value\":null}";
                var c = (CREDENTIAL)Marshal.PtrToStructure(p, typeof(CREDENTIAL));
                string v = Marshal.PtrToStringUni(c.CredentialBlob, (int)c.CredentialBlobSize / 2);
                CredFree(p);
                return "{\"value\":" + Q(v) + "}";
            }
            case "credwrite": {
                string[] tv = arg.Split(new[] { ' ' }, 2);
                byte[] blob = Encoding.Unicode.GetBytes(tv[1]);
                IntPtr mem = Marshal.AllocHGlobal(blob.Length);
                Marshal.Copy(blob, 0, mem, blob.Length);
                var c = new CREDENTIAL { Type = 1, TargetName = tv[0], CredentialBlobSize = (uint)blob.Length, CredentialBlob = mem, Persist = 2, UserName = "Spotify" };
                bool ok = CredWriteW(ref c, 0);
                Marshal.FreeHGlobal(mem);
                return "{\"ok\":" + B(ok) + "}";
            }
            case "creddelete": CredDeleteW(arg, 1, 0); return "{\"ok\":true}";
            case "taskbar": return OnShell(() => { if (tray != IntPtr.Zero) DestroyWindow(tray); tray = MakeTaskbar(); return TaskbarInfo(); });
            case "taskbar2": return OnShell(() => MakeSecondTaskbar());
            case "notaskbar2": return OnShell(() => { if (tray2 != IntPtr.Zero) DestroyWindow(tray2); tray2 = IntPtr.Zero; return "{\"ok\":true}"; });
            case "dragto": return DragTo(uint.Parse(args[0]), Array.ConvertAll(args[1].Split(','), int.Parse));
            case "notaskbar": return OnShell(() => { if (tray2 != IntPtr.Zero) DestroyWindow(tray2); tray2 = IntPtr.Zero; if (tray != IntPtr.Zero) DestroyWindow(tray); tray = IntPtr.Zero; return "{\"ok\":true}"; });
            // Explorer restarting: the taskbar (and every window in it) goes, a new one is made,
            // and programs are told with the TaskbarCreated message.
            case "taskbar-restart": {
                string info = OnShell(() => { DestroyWindow(tray); tray = MakeTaskbar(); return TaskbarInfo(); });
                uint created = RegisterWindowMessageW("TaskbarCreated");
                IntPtr h = IntPtr.Zero;
                while ((h = FindWindowExW(IntPtr.Zero, h, null, null)) != IntPtr.Zero) PostMessageW(h, created, IntPtr.Zero, IntPtr.Zero);
                return info;
            }
            // The taskbar's content layer comes to the front, over the widget.
            case "cover": OnShell(() => SetWindowPos(layer, IntPtr.Zero, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)); return "{\"ok\":true}";
            case "detach": SetParent(MustBand(uint.Parse(arg)), IntPtr.Zero); return "{\"ok\":true}";
            case "band": return BandInfo(uint.Parse(arg));
            case "bandtree": return Tree(Root(MustBand(uint.Parse(arg))));
            case "bandpress": Root(MustBand(uint.Parse(args[0]))).accDoDefaultAction(int.Parse(args[1])); return "{\"ok\":true}";
            case "drag": return Drag(uint.Parse(args[0]), int.Parse(args[1]));
            case "dragpath": return DragPath(uint.Parse(args[0]), Array.ConvertAll(args[1].Split(','), int.Parse), args.Length > 2 && args[2] == "lost", args.Length > 2 && args[2] == "rclick");
            // What the widget answers when Windows asks whether a click on it activates the taskbar (3: no).
            case "mouseactivate": return "{\"answer\":" + (long)Send(MustBand(uint.Parse(arg)), 0x21, tray, (IntPtr)(1 | WM_LBUTTONDOWN << 16)) + "}";
            case "neighbour": return arg == "" ? OnShell(() => NeighbourInfo()) : Neighbour(int.Parse(args[0]), int.Parse(args[1]), args.Length > 2 ? args[2] : "");
            case "glide": return Glide(uint.Parse(args[0]), int.Parse(args[1]), args.Length > 2 && args[2] == "caught");
            case "click": return Click(uint.Parse(args[0]), double.Parse(args[1], System.Globalization.CultureInfo.InvariantCulture));
            case "rclick": return RightClick(uint.Parse(arg));
            // Picks the open menu's first item with the keyboard.
            case "menu-pick": {
                IntPtr h = FindWindowExW(IntPtr.Zero, IntPtr.Zero, "#32768", null);
                if (h == IntPtr.Zero) throw new Exception("no menu is open");
                PostMessageW(h, WM_KEYDOWN, (IntPtr)0x28, IntPtr.Zero); // Down
                PostMessageW(h, WM_KEYDOWN, (IntPtr)0x0D, IntPtr.Zero); // Enter
                return "{\"ok\":true}";
            }
            case "fileversion": {
                var v = FileVersionInfo.GetVersionInfo(arg);
                return "{\"version\":" + Q(v.FileMajorPart + "." + v.FileMinorPart + "." + v.FileBuildPart) + "}";
            }
        }
        throw new Exception("unknown command " + cmd);
    }
}
'@
[AuxDriver]::Start()
while ($null -ne ($line = [Console]::In.ReadLine())) { [AuxDriver]::Feed($line) }
[AuxDriver]::Finish()
