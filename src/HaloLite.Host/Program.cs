using System.Diagnostics;
using HaloLite.Core;
using HaloLite.Core.Config;
using HaloLite.Core.Hid;
using HaloLite.Core.Protocol;

namespace HaloLite.Host;

internal static class Program
{
    [STAThread]
    private static void Main()
    {
        using var mutex = new Mutex(initiallyOwned: true, "Global\\HaloLite_Host_SingleInstance", out bool createdNew);
        if (!createdNew) return;

        var settings = AppSettings.Load();
        var engine = new LyricsEngine(settings.ToEngineOptions());
        using var cts = new CancellationTokenSource();

        // 必须在当前 STA 主线程同步创建窗口并紧接着运行 GetMessageW 循环（切勿在中间 await 切线程！）
        using var tray = new TrayHostWindow { IsPushEnabled = () => engine.LyricsPushEnabled };

        void UpdateTooltip()
        {
            var tip = engine.Status switch
            {
                EngineStatus.NoDevice => "HaloLite - 未检测到音响",
                EngineStatus.Lyrics when engine.CurrentTrack is { } t => $"HaloLite - {t}",
                EngineStatus.NoLyrics when engine.CurrentTrack is { } t => $"HaloLite - {t} (无歌词)",
                EngineStatus.Paused => "HaloLite - 已暂停",
                _ => "HaloLite - 待机中",
            };
            tray.UpdateTooltip(tip);
        }

        void LaunchUi()
        {
            var uiExe = Path.Combine(AppContext.BaseDirectory, "HaloLite.exe");
            if (!File.Exists(uiExe))
            {
                var devExe = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, @"..\..\..\..\HaloLite\bin\x64\Debug\net10.0-windows10.0.26100.0\win-x64\HaloLite.exe"));
                if (File.Exists(devExe)) uiExe = devExe;
            }
            if (File.Exists(uiExe))
            {
                try { Process.Start(new ProcessStartInfo(uiExe) { UseShellExecute = true }); }
                catch { }
            }
        }

        engine.StateChanged += (_, _) => UpdateTooltip();
        tray.OpenRequested += LaunchUi;
        tray.TogglePushRequested += () => engine.SetLyricsPushEnabled(!engine.LyricsPushEnabled);
        tray.DeviceChanged += () => engine.NotifyDeviceChanged();
        tray.RestoreClockRequested += () => _ = Task.Run(async () =>
        {
            try
            {
                var color = Rgb.TryParse(settings.TextColorHex, out var c) ? c : new Rgb(0x66, 0xAF, 0xFF);
                await engine.RunOnDeviceAsync(async d => { await d.SetSceneAsync(settings.RestoreScene, color); return true; });
                engine.InvalidateScreen();
            }
            catch { }
        });
        tray.ExitRequested += () => { cts.Cancel(); tray.RequestQuit(); };

        // 立即启动命名管道服务端与歌词引擎（全部在后台线程，绝不阻塞主线程 Win32 消息循环）
        var ipc = new IpcServer(engine, () => settings, s => settings = s, () => { cts.Cancel(); tray.RequestQuit(); });
        var ipcTask = Task.Run(() => ipc.RunAsync(cts.Token));
        _ = Task.Run(async () =>
        {
            try
            {
                await engine.StartAsync();
                UpdateTooltip();
            }
            catch (Exception ex)
            {
                WriteLog($"Engine start error: {ex}");
            }
        });

        // 在创建托盘窗口的同一 STA 主线程运行消息循环（待机 CPU = 0%，左右键菜单 100% 响应）
        tray.RunMessageLoop();

        cts.Cancel();
        try { ipcTask.Wait(1000); } catch { }
        try { engine.DisposeAsync().AsTask().Wait(1000); } catch { }
    }

    private static void WriteLog(string msg)
    {
        try
        {
            Directory.CreateDirectory(AppSettings.SettingsDir);
            File.AppendAllText(Path.Combine(AppSettings.SettingsDir, "host.log"), $"[{DateTime.Now:yyyy-MM-dd HH:mm:ss}] {msg}\n");
        }
        catch { }
    }
}
