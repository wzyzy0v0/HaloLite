using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace HaloLite.Host;

/// <summary>
/// 轻量原生 Win32 托盘与 USB 插拔消息窗口（带独立消息循环，待机 CPU 0%）。
/// </summary>
internal sealed unsafe class TrayHostWindow : IDisposable
{
    private const uint WM_USER = 0x0400;
    private const uint WM_TRAY = WM_USER + 1;
    private const uint WM_UPDATE_TIP = WM_USER + 2;
    private const uint WM_DEVICECHANGE = 0x0219;
    private const uint WM_LBUTTONUP = 0x0202;
    private const uint WM_LBUTTONDBLCLK = 0x0203;
    private const uint WM_RBUTTONUP = 0x0205;
    private const uint WM_CONTEXTMENU = 0x007B;

    private const uint NIM_ADD = 0x00;
    private const uint NIM_MODIFY = 0x01;
    private const uint NIM_DELETE = 0x02;
    private const uint NIF_MESSAGE = 0x01;
    private const uint NIF_ICON = 0x02;
    private const uint NIF_TIP = 0x04;

    private const uint TPM_RIGHTBUTTON = 0x0002;
    private const uint TPM_RETURNCMD = 0x0100;
    private const uint MF_STRING = 0x0000;
    private const uint MF_SEPARATOR = 0x0800;
    private const uint MF_CHECKED = 0x0008;

    private const uint DBT_DEVTYP_DEVICEINTERFACE = 0x00000005;
    private const uint DBT_DEVICEARRIVAL = 0x8000;
    private const uint DBT_DEVICEREMOVECOMPLETE = 0x8004;

    private const int CMD_OPEN = 1001;
    private const int CMD_TOGGLE_PUSH = 1002;
    private const int CMD_CLOCK = 1003;
    private const int CMD_EXIT = 1004;

    private static readonly Guid HidInterfaceGuid = new("4D1E55B2-F16F-11CF-88CB-001111000030");
    private static readonly uint WM_TASKBARCREATED = RegisterWindowMessageW("TaskbarCreated");

    private static TrayHostWindow? s_instance;

    private nint _hwnd;
    private nint _devNotify;
    private nint _hIcon;
    private volatile string _tooltip = "HaloLite";
    private bool _disposed;

    public Func<bool>? IsPushEnabled { get; set; }
    public event Action? OpenRequested;
    public event Action? TogglePushRequested;
    public event Action? RestoreClockRequested;
    public event Action? ExitRequested;
    public event Action? DeviceChanged;

    public TrayHostWindow()
    {
        s_instance = this;
        var hInst = GetModuleHandleW(null);
        const string className = "HaloLite_HostTrayWindow";

        fixed (char* pClass = className)
        {
            var wc = new WNDCLASSEXW
            {
                cbSize = (uint)sizeof(WNDCLASSEXW),
                lpfnWndProc = &WndProc,
                hInstance = hInst,
                lpszClassName = pClass,
            };
            RegisterClassExW(&wc);
            _hwnd = CreateWindowExW(0, pClass, null, 0, 0, 0, 0, 0, 0, 0, hInst, 0);
        }

        // 优先加载 EXE 内嵌的应用图标（资源 ID 32512），失败再回退系统默认图标
        _hIcon = LoadImageW(hInst, (char*)32512, 1 /* IMAGE_ICON */, 0, 0, 0x0040 /* LR_DEFAULTSIZE */);
        if (_hIcon == 0)
            _hIcon = LoadIconW(0, (char*)32512);

        AddOrUpdateIcon(NIM_ADD);

        var filter = new DEV_BROADCAST_DEVICEINTERFACE
        {
            dbcc_size = (uint)sizeof(DEV_BROADCAST_DEVICEINTERFACE),
            dbcc_devicetype = DBT_DEVTYP_DEVICEINTERFACE,
            dbcc_classguid = HidInterfaceGuid,
        };
        _devNotify = RegisterDeviceNotificationW(_hwnd, &filter, 0);
    }

    public void UpdateTooltip(string tip)
    {
        if (_disposed || _hwnd == 0) return;
        _tooltip = tip.Length > 120 ? tip[..120] : tip;
        PostMessageW(_hwnd, WM_UPDATE_TIP, 0, 0);
    }

    public void RunMessageLoop()
    {
        while (GetMessageW(out var msg, 0, 0, 0) > 0)
        {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    public void RequestQuit()
    {
        if (_hwnd != 0) PostMessageW(_hwnd, 0x0012 /* WM_QUIT */, 0, 0);
    }

    private void AddOrUpdateIcon(uint message)
    {
        if (_hwnd == 0) return;
        var nid = new NOTIFYICONDATAW
        {
            cbSize = (uint)sizeof(NOTIFYICONDATAW),
            hWnd = _hwnd,
            uID = 1,
            uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage = WM_TRAY,
            hIcon = _hIcon,
        };
        var span = _tooltip.AsSpan();
        int len = Math.Min(span.Length, 127);
        for (int i = 0; i < len; i++) nid.szTip[i] = span[i];
        nid.szTip[len] = '\0';
        Shell_NotifyIconW(message, &nid);
    }

    private void ShowContextMenu()
    {
        var menu = CreatePopupMenu();
        if (menu == 0) return;
        try
        {
            bool pushOn = IsPushEnabled?.Invoke() ?? true;
            AppendMenuW(menu, MF_STRING, CMD_OPEN, "打开 HaloLite");
            AppendMenuW(menu, MF_STRING | (pushOn ? MF_CHECKED : 0), CMD_TOGGLE_PUSH, "启用歌词推送");
            AppendMenuW(menu, MF_STRING, CMD_CLOCK, "切回时钟场景");
            AppendMenuW(menu, MF_SEPARATOR, 0, null);
            AppendMenuW(menu, MF_STRING, CMD_EXIT, "退出");

            GetCursorPos(out var pt);
            SetForegroundWindow(_hwnd);
            int cmd = TrackPopupMenuEx(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, pt.X, pt.Y, _hwnd, 0);
            PostMessageW(_hwnd, 0, 0, 0);

            switch (cmd)
            {
                case CMD_OPEN: OpenRequested?.Invoke(); break;
                case CMD_TOGGLE_PUSH: TogglePushRequested?.Invoke(); break;
                case CMD_CLOCK: RestoreClockRequested?.Invoke(); break;
                case CMD_EXIT: ExitRequested?.Invoke(); break;
            }
        }
        finally { DestroyMenu(menu); }
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvStdcall)])]
    private static nint WndProc(nint hwnd, uint msg, nuint wParam, nint lParam)
    {
        var self = s_instance;
        if (self is not null)
        {
            if (msg == WM_TRAY)
            {
                uint ev = (uint)(lParam & 0xFFFF);
                if (ev is WM_LBUTTONUP or WM_LBUTTONDBLCLK) self.OpenRequested?.Invoke();
                else if (ev is WM_RBUTTONUP or WM_CONTEXTMENU) self.ShowContextMenu();
                return 0;
            }
            if (msg == WM_UPDATE_TIP)
            {
                self.AddOrUpdateIcon(NIM_MODIFY);
                return 0;
            }
            if (msg == WM_DEVICECHANGE && ((uint)wParam == DBT_DEVICEARRIVAL || (uint)wParam == DBT_DEVICEREMOVECOMPLETE))
                self.DeviceChanged?.Invoke();
            if (WM_TASKBARCREATED != 0 && msg == WM_TASKBARCREATED)
                self.AddOrUpdateIcon(NIM_ADD);
        }
        return DefWindowProcW(hwnd, msg, wParam, lParam);
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        if (_devNotify != 0) { UnregisterDeviceNotification(_devNotify); _devNotify = 0; }
        if (_hwnd != 0)
        {
            var nid = new NOTIFYICONDATAW { cbSize = (uint)sizeof(NOTIFYICONDATAW), hWnd = _hwnd, uID = 1 };
            Shell_NotifyIconW(NIM_DELETE, &nid);
            DestroyWindow(_hwnd);
            _hwnd = 0;
        }
        if (ReferenceEquals(s_instance, this)) s_instance = null;
    }

    [StructLayout(LayoutKind.Sequential)] private struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] private struct MSG { public nint hwnd; public uint message; public nuint wParam; public nint lParam; public uint time; public POINT pt; }

    [StructLayout(LayoutKind.Sequential)]
    private struct WNDCLASSEXW
    {
        public uint cbSize, style;
        public delegate* unmanaged[Stdcall]<nint, uint, nuint, nint, nint> lpfnWndProc;
        public int cbClsExtra, cbWndExtra;
        public nint hInstance, hIcon, hCursor, hbrBackground;
        public char* lpszMenuName, lpszClassName;
        public nint hIconSm;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct NOTIFYICONDATAW
    {
        public uint cbSize;
        public nint hWnd;
        public uint uID, uFlags, uCallbackMessage;
        public nint hIcon;
        public fixed char szTip[128];
        public uint dwState, dwStateMask;
        public fixed char szInfo[256];
        public uint uVersion;
        public fixed char szInfoTitle[64];
        public uint dwInfoFlags;
        public Guid guidItem;
        public nint hBalloonIcon;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct DEV_BROADCAST_DEVICEINTERFACE
    {
        public uint dbcc_size, dbcc_devicetype, dbcc_reserved;
        public Guid dbcc_classguid;
        public char dbcc_name;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] private static extern nint GetModuleHandleW(string? lpModuleName);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern ushort RegisterClassExW(WNDCLASSEXW* lpwcx);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint CreateWindowExW(uint exStyle, char* cls, char* name, uint style, int x, int y, int w, int h, nint parent, nint menu, nint inst, nint param);
    [DllImport("user32.dll")] private static extern bool DestroyWindow(nint hWnd);
    [DllImport("user32.dll")] private static extern nint DefWindowProcW(nint hWnd, uint msg, nuint wParam, nint lParam);
    [DllImport("user32.dll")] private static extern nint LoadIconW(nint hInst, char* name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint LoadImageW(nint hInst, char* name, uint type, int cx, int cy, uint fuLoad);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern uint RegisterWindowMessageW(string lpString);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] private static extern bool Shell_NotifyIconW(uint dwMessage, NOTIFYICONDATAW* lpData);
    [DllImport("user32.dll")] private static extern nint CreatePopupMenu();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern bool AppendMenuW(nint hMenu, uint uFlags, nuint uIDNewItem, string? lpNewItem);
    [DllImport("user32.dll")] private static extern bool DestroyMenu(nint hMenu);
    [DllImport("user32.dll")] private static extern int TrackPopupMenuEx(nint hMenu, uint uFlags, int x, int y, nint hWnd, nint lptpm);
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out POINT lpPoint);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint hWnd);
    [DllImport("user32.dll")] private static extern bool PostMessageW(nint hWnd, uint msg, nuint wParam, nint lParam);
    [DllImport("user32.dll")] private static extern int GetMessageW(out MSG lpMsg, nint hWnd, uint min, uint max);
    [DllImport("user32.dll")] private static extern bool TranslateMessage(MSG* lpMsg);
    [DllImport("user32.dll")] private static extern nint DispatchMessageW(MSG* lpMsg);
    [DllImport("user32.dll")] private static extern nint RegisterDeviceNotificationW(nint hRecipient, void* filter, uint flags);
    [DllImport("user32.dll")] private static extern bool UnregisterDeviceNotification(nint handle);
}
