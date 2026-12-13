using System.Text;
using HaloLite.Core;
using HaloLite.Core.Hid;
using HaloLite.Core.Protocol;

// 开发/调试用命令行工具：验证 HID 协议在真机上是否工作。
Console.OutputEncoding = Encoding.UTF8;

if (args.Length == 0 || args[0] is "-h" or "--help" or "help")
{
    Console.WriteLine("""
        用法: halo <命令> [参数]
          probe                                列出所有花再 HID 接口（诊断）
          status                               检测设备
          watch [播放器关键字] [#RRGGBB]        监听 SMTC 并推送歌词到屏幕（Ctrl+C 退出）
          text <文字> [center|left|right|scroll] [#RRGGBB]
          scene <clock|game|work|read|cats|dogs|memes|cyber|waves> [#RRGGBB]
          color <#RRGGBB>                      屏幕主题色
          sync                                 屏幕颜色同步氛围灯
          time                                 同步电脑本地时间到音响时钟
          volume [0-16]                        查询/设置硬件音量
          light <breathing|colortide|static|ripple|flow|dynamic> [#RRGGBB] [low|medium|high] [1-10]
          light on|off
        """);
    return 0;
}

if (args[0] == "probe")
{
    foreach (var line in HaloDevice.Probe()) Console.WriteLine(line);
    return 0;
}

if (args[0].Equals("watch", StringComparison.OrdinalIgnoreCase))
{
    var opt = new EngineOptions();
    for (int i = 1; i < args.Length; i++)
    {
        if (Rgb.TryParse(args[i], out var c)) opt.TextColor = c;
        else opt.PreferredAppId = args[i];
    }

    await using var engine = new LyricsEngine(opt);
    engine.Log += msg => Console.WriteLine($"[{DateTime.Now:HH:mm:ss}] {msg}");
    string? lastPrinted = null;
    engine.StateChanged += (_, _) =>
    {
        if (engine.CurrentText is { Length: > 0 } txt && txt != lastPrinted)
        {
            lastPrinted = txt;
            Console.WriteLine($"[{DateTime.Now:HH:mm:ss}] ♫ {txt}");
        }
    };

    using var cts = new CancellationTokenSource();
    Console.CancelKeyPress += (_, e) => { e.Cancel = true; cts.Cancel(); };

    Console.WriteLine("开始监听 SMTC，按 Ctrl+C 退出...");
    await engine.StartAsync();
    var sessions = engine.GetMediaSessions();
    if (sessions.Count > 0)
        Console.WriteLine($"当前媒体会话: {string.Join(", ", sessions)}");

    try { await Task.Delay(Timeout.Infinite, cts.Token); }
    catch (OperationCanceledException) { }
    Console.WriteLine("已退出监听。");
    return 0;
}

using var device = HaloDevice.TryOpen();
if (device is null)
{
    Console.Error.WriteLine("未找到 Halo 控制接口 (VID 2D99 / PID A160|A106 / MI_04 / UsagePage FF14)。请确认数据线连接，并关闭 TempoHub 后重试。");
    return 2;
}

string Arg(int i, string def) => args.Length > i ? args[i] : def;
Rgb Color(int i) => Rgb.Parse(Arg(i, "#FFFFFF"));

try
{
    switch (args[0].ToLowerInvariant())
    {
        case "status":
            Console.WriteLine($"已连接: {device.Product}");
            Console.WriteLine($"路径: {device.Path}");
            var v = await device.GetVolumeAsync();
            Console.WriteLine(v is { } vol ? $"硬件音量: {vol.Current}/{vol.Maximum}" : "音量查询无响应");
            break;

        case "text":
            var layout = Arg(2, "center").ToLowerInvariant() switch
            {
                "left" => TextLayout.Left,
                "right" => TextLayout.Right,
                "scroll" => TextLayout.ScrollRightToLeft,
                _ => TextLayout.Center,
            };
            await device.ShowTextAsync(Arg(1, "HaloLite"), layout, Color(3));
            Console.WriteLine("已发送");
            break;

        case "scene":
            await device.SetSceneAsync(Enum.Parse<Scene>(Arg(1, "clock"), ignoreCase: true), Color(2));
            Console.WriteLine("已切换场景");
            break;

        case "color":
            await device.SetScreenColorAsync(Color(1));
            Console.WriteLine("已设置屏幕颜色");
            break;

        case "sync":
            Console.WriteLine(await device.SyncScreenColorWithAmbientAsync() ? "已同步" : "读取灯光颜色失败");
            break;

        case "time":
            var (timeOk, syncedAt) = await device.SyncTimeAsync();
            Console.WriteLine(timeOk ? $"时钟已同步: {syncedAt:yyyy-MM-dd HH:mm:ss}" : "同步失败（设备未确认）");
            break;

        case "volume":
            if (args.Length > 1)
                Console.WriteLine(await device.SetVolumeAsync(int.Parse(args[1])) ? "设置成功（已回读校验）" : "设置后回读不一致");
            else
                Console.WriteLine((await device.GetVolumeAsync()) is { } q ? $"{q.Current}/{q.Maximum}" : "无响应");
            break;

        case "light":
            var mode = Arg(1, "on").ToLowerInvariant();
            if (mode is "on" or "off")
            {
                await device.SetAmbientPowerAsync(mode == "on");
            }
            else
            {
                var effect = Enum.Parse<AmbientEffect>(mode, ignoreCase: true);
                var brightness = Enum.Parse<AmbientBrightness>(Arg(3, "medium"), ignoreCase: true);
                await device.SetAmbientAsync(effect, Color(2), brightness, int.Parse(Arg(4, "5")));
            }
            Console.WriteLine("已设置灯光");
            break;

        default:
            Console.Error.WriteLine($"未知命令: {args[0]}");
            return 1;
    }
    return 0;
}
catch (Exception ex)
{
    Console.Error.WriteLine($"失败: {ex.Message}");
    return 1;
}
