# Finds the names of the functions in a crash of Firn.exe. The log of such a session has a line
# `panic ... stack=["+0x1f2e", ...]`. Give this the .pdb that was kept when that Firn.exe was built,
# and the line:
#   powershell -ExecutionPolicy Bypass -File packaging\windows\names.ps1 Firn-Windows-x86_64.pdb '+0x1f2e'
param([Parameter(Mandatory)][string]$Pdb, [Parameter(Mandatory)][string]$Line)
$ErrorActionPreference = 'Stop'

Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Names {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Symbol {
        public uint Bytes, Type; public ulong A, B; public uint Index, Size; public ulong Base; public uint Flags;
        public ulong Value, Address; public uint Register, Scope, Tag, Length, Room;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 2000)] public string Name;
    }
    [StructLayout(LayoutKind.Sequential)] struct Row {
        public uint Bytes; public IntPtr Key; public uint Number; public IntPtr File; public ulong Address;
    }
    const string D = "dbghelp.dll"; const CharSet U = CharSet.Unicode;
    [DllImport(D)] static extern uint SymSetOptions(uint options);
    [DllImport(D, CharSet = U)] static extern bool SymInitializeW(IntPtr p, string path, bool all);
    [DllImport(D, CharSet = U)] static extern ulong SymLoadModuleExW(IntPtr p, IntPtr file, string image, string module, ulong at, uint size, IntPtr data, uint flags);
    [DllImport(D, CharSet = U)] static extern bool SymFromNameW(IntPtr p, string name, ref Symbol s);
    [DllImport(D)] static extern uint SymAddrIncludeInlineTrace(IntPtr p, ulong at);
    [DllImport(D)] static extern bool SymQueryInlineTrace(IntPtr p, ulong start, uint context, ulong back, ulong at, out uint inner, out uint index);
    [DllImport(D, CharSet = U)] static extern bool SymFromInlineContextW(IntPtr p, ulong at, uint context, out ulong off, ref Symbol s);
    [DllImport(D, CharSet = U)] static extern bool SymGetLineFromInlineContextW(IntPtr p, ulong at, uint context, ulong module, out uint off, ref Row r);
    static readonly IntPtr P = new IntPtr(1);
    static Symbol Empty() { return new Symbol { Bytes = 88, Room = 1999 }; }

    public static ulong Load(string pdb) {
        SymSetOptions(0x12); // Plain names, and lines.
        SymInitializeW(P, null, false);
        if (SymLoadModuleExW(P, IntPtr.Zero, pdb, "Firn", 0x140000000, 0x10000000, IntPtr.Zero, 0) == 0) throw new Exception("cannot read " + pdb);
        var run = Empty();
        if (!SymFromNameW(P, "Firn!firn_app::run", ref run)) throw new Exception("no firn_app::run in " + pdb);
        return run.Address;
    }
    public static void Print(ulong at) {
        uint more = SymAddrIncludeInlineTrace(P, at), context = 0, index;
        if (more > 0 && !SymQueryInlineTrace(P, at, 0, at, at, out context, out index)) more = 0;
        for (uint i = 0; i <= more; i++) {
            var s = Empty(); var r = new Row { Bytes = (uint)Marshal.SizeOf(typeof(Row)) }; ulong far; uint off;
            if (!SymFromInlineContextW(P, at, context + i, out far, ref s)) return;
            var line = SymGetLineFromInlineContextW(P, at, context + i, 0, out off, ref r) ? Marshal.PtrToStringUni(r.File) + ":" + r.Number : "";
            Console.WriteLine(s.Name + "  " + line);
        }
    }
}
'@
$run = [Names]::Load((Resolve-Path $Pdb))
foreach ($far in [regex]::Matches($Line, '([+-])0x([0-9a-f]+)')) {
    $way = [Convert]::ToInt64($far.Groups[2].Value, 16)
    if ($far.Groups[1].Value -eq '-') { $way = -$way }
    # A call goes back to the instruction after it.
    [Names]::Print([uint64]([int64]$run + $way - 1))
}
