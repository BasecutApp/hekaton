<#
Stops a screen test run the moment a person touches the mouse or keyboard.

  powershell -STA -File guard.ps1 -Watch <pid> -Flag <file>

Low-level hooks see every mouse and key event. Input that programs make (Hekaton's own, the tests'
stand-in person) carries Windows' "injected" flag; a real mouse or keyboard does not. The first
event without that flag ends the run: the process tree of -Watch is killed and -Flag is written.
The hooks keep nothing and pass every event on. Input over Parsec or another remote tool is injected
too, so a remote person is not seen: the run must start only when nobody is connected.
The guard ends by itself when -Watch exits.
#>
param([Parameter(Mandatory)] [int]$Watch, [Parameter(Mandatory)] [string]$Flag)
Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
public static class HkGuard {
    delegate IntPtr Proc(int code, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SetWindowsHookEx(int id, Proc fn, IntPtr mod, uint tid);
    [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int code, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool PeekMessage(out MSG m, IntPtr h, uint a, uint b, uint r);
    [DllImport("kernel32.dll")] static extern IntPtr GetModuleHandle(string n);
    [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr h; public uint m; public IntPtr w; public IntPtr l; public uint t; public int x; public int y; }
    static Proc mouse = Mouse, keys = Keys;
    public static volatile string Seen = null;
    static IntPtr Mouse(int code, IntPtr w, IntPtr l) {
        // MSLLHOOKSTRUCT.flags at offset 12: bit 0 = injected
        if (code >= 0 && (Marshal.ReadInt32(l, 12) & 1) == 0 && Seen == null) Seen = "mouse";
        return CallNextHookEx(IntPtr.Zero, code, w, l);
    }
    static IntPtr Keys(int code, IntPtr w, IntPtr l) {
        // KBDLLHOOKSTRUCT.flags at offset 8: bit 4 = injected
        if (code >= 0 && (Marshal.ReadInt32(l, 8) & 0x10) == 0 && Seen == null) Seen = "keyboard";
        return CallNextHookEx(IntPtr.Zero, code, w, l);
    }
    public static string Run(int pid) {
        IntPtr mod = GetModuleHandle(null);
        SetWindowsHookEx(14, mouse, mod, 0);
        SetWindowsHookEx(13, keys, mod, 0);
        Process p; try { p = Process.GetProcessById(pid); } catch { return null; }
        MSG m;
        while (Seen == null) {
            while (PeekMessage(out m, IntPtr.Zero, 0, 0, 1)) { }
            if (p.WaitForExit(20)) return null;
        }
        return Seen;
    }
}
'@
$seen = [HkGuard]::Run($Watch)
if ($seen) {
    "a person used the $seen at $(Get-Date -Format HH:mm:ss): run stopped" | Out-File $Flag -Encoding utf8
    & taskkill.exe /T /F /PID $Watch 2>&1 | Out-Null
}
