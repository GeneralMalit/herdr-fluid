# Reads and writes System.AppUserModel.ID (PKEY_AppUserModel_ID) on .lnk shortcuts
# through the shell link's property store. WScript.Shell alone cannot set this property,
# and Windows groups taskbar buttons and pinned items with the running process's AUMID.

if (-not ('HerdrShortcutAumid' -as [type])) {
    # PROPVARIANT is 24 bytes on 64-bit and 16 on 32-bit (header plus union).
    $propVariantSize = if ([IntPtr]::Size -eq 8) { 24 } else { 16 }
    $interopSource = @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

public static class HerdrShortcutAumid
{
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    private struct PropertyKey
    {
        public Guid fmtid;
        public uint pid;
        public PropertyKey(Guid fmtid, uint pid) { this.fmtid = fmtid; this.pid = pid; }
    }

    [StructLayout(LayoutKind.Explicit, Pack = 4, Size = __PROPVARIANT_SIZE__)]
    private struct PropVariant
    {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(8)] public IntPtr pointer;
    }

    // CLSID_ShellLink
    [ComImport]
    [Guid("00021401-0000-0000-C000-000000000046")]
    private class ShellLink
    {
    }

    [ComImport]
    [Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        void GetCount(out uint count);
        void GetAt(uint index, out PropertyKey key);
        void GetValue(ref PropertyKey key, out PropVariant value);
        void SetValue(ref PropertyKey key, ref PropVariant value);
        void Commit();
    }

    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PropVariant value);

    // PKEY_AppUserModel_ID: {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, 5
    private static readonly Guid AppUserModelIdFormat = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3");
    private const uint PidAppUserModelId = 5;
    private const ushort VtLpwstr = 31;

    private static object Load(string path)
    {
        object link = new ShellLink();
        ((IPersistFile)link).Load(path, 2); // STGM_READWRITE
        return link;
    }

    public static string Get(string path)
    {
        object link = Load(path);
        try
        {
            var store = (IPropertyStore)link;
            var key = new PropertyKey(AppUserModelIdFormat, PidAppUserModelId);
            PropVariant value;
            store.GetValue(ref key, out value);
            try
            {
                if (value.vt != VtLpwstr) return "";
                return Marshal.PtrToStringUni(value.pointer) ?? "";
            }
            finally
            {
                PropVariantClear(ref value);
            }
        }
        finally
        {
            Marshal.FinalReleaseComObject(link);
        }
    }

    public static void Set(string path, string value)
    {
        object link = Load(path);
        try
        {
            var store = (IPropertyStore)link;
            var key = new PropertyKey(AppUserModelIdFormat, PidAppUserModelId);
            var pv = new PropVariant { vt = VtLpwstr, pointer = Marshal.StringToCoTaskMemUni(value) };
            try
            {
                store.SetValue(ref key, ref pv);
                store.Commit();
            }
            finally
            {
                Marshal.FreeCoTaskMem(pv.pointer);
            }
            ((IPersistFile)link).Save(path, true);
        }
        finally
        {
            Marshal.FinalReleaseComObject(link);
        }
    }
}
'@
    Add-Type -TypeDefinition $interopSource.Replace('__PROPVARIANT_SIZE__', "$propVariantSize")
}

function Set-ShortcutAppUserModelId {
    param([Parameter(Mandatory = $true)][string]$Path, [Parameter(Mandatory = $true)][string]$AppUserModelId)
    $full = [IO.Path]::GetFullPath($Path)
    if (-not (Test-Path -LiteralPath $full)) { throw "Shortcut not found: $full" }
    [HerdrShortcutAumid]::Set($full, $AppUserModelId)
}

function Get-ShortcutAppUserModelId {
    param([Parameter(Mandatory = $true)][string]$Path)
    $full = [IO.Path]::GetFullPath($Path)
    if (-not (Test-Path -LiteralPath $full)) { throw "Shortcut not found: $full" }
    [HerdrShortcutAumid]::Get($full)
}
