# Drives a running Aux for the e2e tests, the way a screen reader does: it reads the flyout's
# Microsoft Active Accessibility object (names, roles, states and values of every drawn control)
# and presses controls with their default action. Keys and the wheel go to the flyout as window
# messages. One command per line on stdin; one JSON line back on stdout.
#   attach PID | show | hide | tree | press ID | focus ID | key VK | wheel NOTCHES | quit
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies Accessibility -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Accessibility;

public static class AuxDriver {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("oleacc.dll")] static extern int AccessibleObjectFromWindow(IntPtr h, uint id, ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out object o);
    [DllImport("oleacc.dll")] static extern int AccessibleChildren(IAccessible parent, int start, int count, [Out] object[] children, out int obtained);
    struct RECT { public int L, T, R, B; }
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

    const uint WM_APP = 0x8000, WM_SHOW = WM_APP + 4, WM_QUIT_APP = WM_APP + 7, WM_ACCESS_FOCUS = WM_APP + 10;
    const uint WM_CLOSE = 0x0010, WM_KEYDOWN = 0x0100, WM_MOUSEWHEEL = 0x020A, OBJID_CLIENT = 0xFFFFFFFC;
    static IntPtr main, panel;

    static IntPtr Find(string cls, uint pid) {
        IntPtr h = IntPtr.Zero;
        while (true) {
            h = FindWindowExW(IntPtr.Zero, h, cls, null);
            if (h == IntPtr.Zero) return h;
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid) return h;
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

    static string Try(Func<string> f) { try { return f(); } catch { return null; } }

    static IAccessible Root() {
        Guid iid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
        object o;
        int hr = AccessibleObjectFromWindow(panel, OBJID_CLIENT, ref iid, out o);
        if (hr != 0) throw new Exception("no accessible object (0x" + hr.ToString("x") + ")");
        return (IAccessible)o;
    }

    static bool WaitVisible(bool want, int ms) {
        for (int t = 0; t < ms; t += 25) { if (IsWindowVisible(panel) == want) return true; Thread.Sleep(25); }
        return IsWindowVisible(panel) == want;
    }

    public static string Run(string line) {
        string[] a = line.Trim().Split(new[] { ' ' }, 2);
        string cmd = a[0], arg = a.Length > 1 ? a[1] : "";
        switch (cmd) {
            case "attach": {
                uint pid = uint.Parse(arg);
                main = Find("AuxMain", pid); panel = Find("AuxPanel", pid);
                return "{\"main\":" + (main != IntPtr.Zero ? "true" : "false") + ",\"panel\":" + (panel != IntPtr.Zero ? "true" : "false") + "}";
            }
            case "show":
                if (!IsWindowVisible(panel)) PostMessageW(main, WM_SHOW, IntPtr.Zero, IntPtr.Zero);
                return "{\"visible\":" + (WaitVisible(true, 3000) ? "true" : "false") + "}";
            case "hide":
                PostMessageW(panel, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
                return "{\"visible\":" + (WaitVisible(false, 3000) ? "false" : "true") + "}";
            case "tree": {
                if (!IsWindowVisible(panel)) return "{\"visible\":false}";
                IAccessible root = Root();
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
            case "press": Root().accDoDefaultAction(int.Parse(arg)); return "{\"ok\":true}";
            case "focus": SendMessageW(panel, WM_ACCESS_FOCUS, (IntPtr)int.Parse(arg), IntPtr.Zero); return "{\"ok\":true}";
            case "key": SendMessageW(panel, WM_KEYDOWN, (IntPtr)int.Parse(arg), IntPtr.Zero); return "{\"ok\":true}";
            case "wheel": {
                RECT r; GetWindowRect(panel, out r);
                int x = (r.L + r.R) / 2, y = r.T + (r.B - r.T) / 3;
                int delta = Math.Max(-273, Math.Min(273, int.Parse(arg))) * 120; // a 16-bit field
                SendMessageW(panel, WM_MOUSEWHEEL, (IntPtr)((delta & 0xFFFF) << 16), (IntPtr)(((y & 0xFFFF) << 16) | (x & 0xFFFF)));
                return "{\"ok\":true}";
            }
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
                return "{\"ok\":" + (ok ? "true" : "false") + "}";
            }
            case "creddelete": CredDeleteW(arg, 1, 0); return "{\"ok\":true}";
            case "quit": PostMessageW(main, WM_QUIT_APP, IntPtr.Zero, IntPtr.Zero); return "{\"ok\":true}";
        }
        throw new Exception("unknown command " + cmd);
    }
}
'@
[Console]::Out.WriteLine('{"ready":true}')
while ($null -ne ($line = [Console]::In.ReadLine())) {
    try { $out = [AuxDriver]::Run($line) }
    catch { $msg = $_.Exception.InnerException; if (-not $msg) { $msg = $_.Exception }; $out = '{"error":' + (ConvertTo-Json ([string]$msg.Message) -Compress) + '}' }
    [Console]::Out.WriteLine($out)
}
