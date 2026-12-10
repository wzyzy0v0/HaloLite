using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace HaloLite.Core.Hid;

/// <summary>最小化的 Win32 HID 互操作（LibraryImport 源生成，AOT 安全）。</summary>
internal static unsafe partial class NativeHid
{
    public const uint GENERIC_READ = 0x80000000;
    public const uint GENERIC_WRITE = 0x40000000;
    public const uint FILE_SHARE_READ = 0x1;
    public const uint FILE_SHARE_WRITE = 0x2;
    public const uint OPEN_EXISTING = 3;
    public const uint FILE_FLAG_OVERLAPPED = 0x40000000;
    public const int HIDP_STATUS_SUCCESS = 0x00110000;
    public const int CR_SUCCESS = 0;
    public const uint CM_GET_DEVICE_INTERFACE_LIST_PRESENT = 0;

    [StructLayout(LayoutKind.Sequential)]
    public struct HIDP_CAPS
    {
        public ushort Usage;
        public ushort UsagePage;
        public ushort InputReportByteLength;
        public ushort OutputReportByteLength;
        public ushort FeatureReportByteLength;
        public fixed ushort Reserved[17];
        public ushort NumberLinkCollectionNodes;
        public ushort NumberInputButtonCaps;
        public ushort NumberInputValueCaps;
        public ushort NumberInputDataIndices;
        public ushort NumberOutputButtonCaps;
        public ushort NumberOutputValueCaps;
        public ushort NumberOutputDataIndices;
        public ushort NumberFeatureButtonCaps;
        public ushort NumberFeatureValueCaps;
        public ushort NumberFeatureDataIndices;
    }

    [LibraryImport("hid.dll")]
    public static partial void HidD_GetHidGuid(out Guid hidGuid);

    [LibraryImport("hid.dll")]
    [return: MarshalAs(UnmanagedType.U1)]
    public static partial bool HidD_GetPreparsedData(SafeFileHandle device, out nint preparsedData);

    [LibraryImport("hid.dll")]
    [return: MarshalAs(UnmanagedType.U1)]
    public static partial bool HidD_FreePreparsedData(nint preparsedData);

    [LibraryImport("hid.dll")]
    public static partial int HidP_GetCaps(nint preparsedData, out HIDP_CAPS caps);

    [LibraryImport("hid.dll")]
    [return: MarshalAs(UnmanagedType.U1)]
    public static partial bool HidD_GetProductString(SafeFileHandle device, char* buffer, uint bufferLength);

    [LibraryImport("kernel32.dll", EntryPoint = "CreateFileW", SetLastError = true, StringMarshalling = StringMarshalling.Utf16)]
    public static partial SafeFileHandle CreateFile(string fileName, uint access, uint share, nint securityAttributes,
        uint creationDisposition, uint flags, nint template);

    [LibraryImport("cfgmgr32.dll", EntryPoint = "CM_Get_Device_Interface_List_SizeW")]
    public static partial int CM_Get_Device_Interface_List_Size(out uint length, in Guid interfaceClass, nint deviceId, uint flags);

    [LibraryImport("cfgmgr32.dll", EntryPoint = "CM_Get_Device_Interface_ListW")]
    public static partial int CM_Get_Device_Interface_List(in Guid interfaceClass, nint deviceId, char* buffer, uint length, uint flags);

    /// <summary>列出当前所有在线 HID 设备接口路径。</summary>
    public static List<string> GetHidInterfacePaths()
    {
        HidD_GetHidGuid(out var guid);
        var result = new List<string>();
        for (int attempt = 0; attempt < 3; attempt++)
        {
            if (CM_Get_Device_Interface_List_Size(out uint len, guid, 0, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || len <= 1)
                return result;
            var buffer = new char[len];
            fixed (char* p = buffer)
            {
                // 列表可能在两次调用间变化（设备插拔），失败则重试
                if (CM_Get_Device_Interface_List(guid, 0, p, len, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS)
                    continue;
            }
            foreach (var s in new string(buffer).Split('\0', StringSplitOptions.RemoveEmptyEntries))
                result.Add(s);
            return result;
        }
        return result;
    }

    public static bool TryGetCaps(SafeFileHandle handle, out HIDP_CAPS caps)
    {
        caps = default;
        if (!HidD_GetPreparsedData(handle, out var data)) return false;
        try { return HidP_GetCaps(data, out caps) == HIDP_STATUS_SUCCESS; }
        finally { HidD_FreePreparsedData(data); }
    }

    public static string GetProductString(SafeFileHandle handle)
    {
        char* buf = stackalloc char[128];
        if (!HidD_GetProductString(handle, buf, 256)) return string.Empty;
        return new string(buf).TrimEnd('\0');
    }
}
