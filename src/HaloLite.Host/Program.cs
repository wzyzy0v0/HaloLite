using System.Diagnostics;
using HaloLite.Core;
using HaloLite.Core.Config;
using HaloLite.Core.Hid;
using HaloLite.Core.Protocol;
using HaloLite.Host;

// 全局单实例保护
using var mutex = new Mutex(initiallyOwned: true, "Global\\HaloLite_Host_SingleInstance", out bool createdNew);
if (!createdNew) return;

var settings = AppSettings.Load();
await using var engine = new LyricsEngine(settings.ToEngineOptions());
using var cts = new CancellationTokenSource();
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
        // 开发调试回退路径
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

await engine.StartAsync();
UpdateTooltip();

var ipc = new IpcServer(engine, () => settings, s => settings = s, () => { cts.Cancel(); tray.RequestQuit(); });
var ipcTask = Task.Run(() => ipc.RunAsync(cts.Token));

// 阻塞在 Win32 消息循环（待机 CPU = 0%）
tray.RunMessageLoop();

cts.Cancel();
try { await ipcTask; } catch { }
