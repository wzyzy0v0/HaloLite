using System.Diagnostics;
using System.Runtime.InteropServices;
using HaloLite.Core.Config;
using HaloLite.Core.Ipc;
using Microsoft.UI.Xaml;

namespace HaloLite;

public partial class App : Application
{
    private MainWindow? _mainWindow;
    private Mutex? _uiMutex;

    public static App CurrentApp => (App)Current;
    public AppSettings Settings { get; private set; } = AppSettings.Load();

    public App()
    {
        InitializeComponent();
    }

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        // UI 进程单实例：如果已经打开，尝试将其激活到前台后退出当前重复实例
        _uiMutex = new Mutex(initiallyOwned: true, "Global\\HaloLite_UI_SingleInstance", out bool createdNew);
        if (!createdNew)
        {
            var existing = FindWindowW(null, "HaloLite");
            if (existing != 0)
            {
                ShowWindow(existing, 9 /* SW_RESTORE */);
                SetForegroundWindow(existing);
            }
            Exit();
            return;
        }

        // 确保后台托盘服务 HaloLite.Host 正在运行
        await EnsureHostRunningAsync();

        _mainWindow = new MainWindow();
        _mainWindow.Closed += (_, _) =>
        {
            _uiMutex?.Dispose();
            // 关闭窗口即彻底退出 WinUI 3 进程，释放 100% UI 内存；后台 HaloLite.Host 继续常驻托盘
            Exit();
        };
        _mainWindow.Activate();
    }

    public void ReloadLocalSettings() => Settings = AppSettings.Load();

    private static async Task EnsureHostRunningAsync()
    {
        if (await HaloIpc.IsHostRunningAsync()) return;

        var hostExe = Path.Combine(AppContext.BaseDirectory, "HaloLite.Host.exe");
        if (!File.Exists(hostExe))
        {
            var devExe = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, @"..\..\..\..\..\HaloLite.Host\bin\Debug\net10.0-windows10.0.26100.0\win-x64\HaloLite.Host.exe"));
            if (File.Exists(devExe)) hostExe = devExe;
        }
        if (!File.Exists(hostExe)) return;

        try
        {
            Process.Start(new ProcessStartInfo(hostExe) { UseShellExecute = true });
            for (int i = 0; i < 15; i++)
            {
                await Task.Delay(150);
                if (await HaloIpc.IsHostRunningAsync()) return;
            }
        }
        catch { }
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint FindWindowW(string? lpClassName, string? lpWindowName);
    [DllImport("user32.dll")] private static extern bool ShowWindow(nint hWnd, int nCmdShow);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint hWnd);
}
