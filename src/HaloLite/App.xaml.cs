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
        UnhandledException += (_, e) =>
        {
            try
            {
                Directory.CreateDirectory(AppSettings.SettingsDir);
                File.AppendAllText(Path.Combine(AppSettings.SettingsDir, "ui.log"),
                    $"[{DateTime.Now:yyyy-MM-dd HH:mm:ss}] {e.Exception}\n");
            }
            catch { }
        };
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        // UI 进程单实例：如果已有主窗口，直接激活到前台后退出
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

        // 先同步创建并显示主窗口（绝不在创建窗口前 await，保证秒开）
        _mainWindow = new MainWindow();
        _mainWindow.Closed += (_, _) =>
        {
            _uiMutex?.Dispose();
            Exit();
        };
        _mainWindow.Activate();

        // 后台异步确保 HaloLite.Host 正在运行
        _ = EnsureHostRunningAsync();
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
        }
        catch { }
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint FindWindowW(string? lpClassName, string? lpWindowName);
    [DllImport("user32.dll")] private static extern bool ShowWindow(nint hWnd, int nCmdShow);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint hWnd);
}
