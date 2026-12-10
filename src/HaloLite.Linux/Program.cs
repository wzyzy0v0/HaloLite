using System.Text;
using System.Text.Json;
using HaloLite.Core.Protocol;
using HaloLite.Linux.Engine;
using HaloLite.Linux.Hid;

// HaloLite Linux 版命令行：命令集与 Windows 版 HaloLite.Cli 对齐，另加 daemon/watch 的 MPRIS 歌词同步。
Console.OutputEncoding = Encoding.UTF8;

if (args.Length == 0 || args[0] is "-h" or "--help" or "help")
{
    Console.WriteLine("""
        用法: halolite <命令> [参数]
          probe                                列出所有花再 hidraw 接口（诊断）
          status                               检测设备并查询音量
          watch [播放器关键字] [#RRGGBB]        监听 MPRIS 并推送歌词到屏幕（Ctrl+C 退出；systemd 用此命令）
          text <文字> [center|left|right|scroll] [#RRGGBB]
          scene <clock|game|work|read|cats|dogs|memes|cyber|waves> [#RRGGBB]
          color <#RRGGBB>                      屏幕主题色
          sync                                 屏幕颜色同步氛围灯
          volume [0-16]                        查询/设置硬件音量
          light <breathing|colortide|static|ripple|flow|dynamic> [#RRGGBB] [low|medium|high] [1-10]
          light on|off

        配置文件: ~/.config/halolite/config.json（可选，字段见 src/HaloLite.Linux/README.md）
        设备权限: 需要 udev 规则 packaging/99-halolite.rules，否则打开 /dev/hidraw* 会被拒绝。
        """);
    return 0;
}

if (args[0] == "probe")
{
    var any = false;
    foreach (var line in HidrawDevice.Probe()) { Console.WriteLine(line); any = true; }
    if (!any) Console.WriteLine("未发现花再 hidraw 接口（VID 2D99）。");
    return 0;
}

if (args[0].Equals("watch", StringComparison.OrdinalIgnoreCase))
{
    var opt = LoadConfig();
    for (int i = 1; i < args.Length; i++)
    {
        if (Rgb.TryParse(args[i], out var c)) opt.TextColor = c;
        else opt.PreferredAppId = args[i];
    }

    await using var engine = new LinuxLyricsEngine(opt);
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

    Console.WriteLine("开始监听 MPRIS，按 Ctrl+C 退出...");
    try
    {
        await engine.StartAsync();
    }
    catch (Exception ex)
    {
        Console.Error.WriteLine($"无法连接会话 D-Bus: {ex.Message}（请在桌面会话内运行，或确认 DBUS_SESSION_BUS_ADDRESS 已设置）");
        return 2;
    }
    var sessions = engine.GetMediaSessions();
    if (sessions.Count > 0)
        Console.WriteLine($"当前 MPRIS 播放器: {string.Join(", ", sessions)}");

    try { await Task.Delay(Timeout.Infinite, cts.Token); }
    catch (OperationCanceledException) { }
    Console.WriteLine("已退出监听。");
    return 0;
}

HidrawDevice? device;
try
{
    device = HidrawDevice.TryOpen();
}
catch (UnauthorizedAccessException)
{
    Console.Error.WriteLine("打开 /dev/hidraw* 权限不足。请先安装 udev 规则 packaging/99-halolite.rules 并重新插拔设备。");
    return 2;
}
if (device is null)
{
    Console.Error.WriteLine("未找到 Halo 控制接口 (VID 2D99 / PID A160|A106 / UsagePage FF14)。请确认数据线已连接。");
    return 2;
}
using var dev = device;

string Arg(int i, string def) => args.Length > i ? args[i] : def;
Rgb Color(int i) => Rgb.Parse(Arg(i, "#FFFFFF"));

try
{
    switch (args[0].ToLowerInvariant())
    {
        case "status":
            Console.WriteLine($"已连接: {dev.Product}");
            Console.WriteLine($"路径: {dev.Path}");
            var v = await dev.GetVolumeAsync();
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
            await dev.ShowTextAsync(Arg(1, "HaloLite"), layout, Color(3));
            Console.WriteLine("已发送");
            break;

        case "scene":
            await dev.SetSceneAsync(Enum.Parse<Scene>(Arg(1, "clock"), ignoreCase: true), Color(2));
            Console.WriteLine("已切换场景");
            break;

        case "color":
            await dev.SetScreenColorAsync(Color(1));
            Console.WriteLine("已设置屏幕颜色");
            break;

        case "sync":
            Console.WriteLine(await dev.SyncScreenColorWithAmbientAsync() ? "已同步" : "读取灯光颜色失败");
            break;

        case "volume":
            if (args.Length > 1)
                Console.WriteLine(await dev.SetVolumeAsync(int.Parse(args[1])) ? "设置成功（已回读校验）" : "设置后回读不一致");
            else
                Console.WriteLine((await dev.GetVolumeAsync()) is { } q ? $"{q.Current}/{q.Maximum}" : "无响应");
            break;

        case "light":
            var mode = Arg(1, "on").ToLowerInvariant();
            if (mode is "on" or "off")
            {
                await dev.SetAmbientPowerAsync(mode == "on");
            }
            else
            {
                var effect = Enum.Parse<AmbientEffect>(mode, ignoreCase: true);
                var brightness = Enum.Parse<AmbientBrightness>(Arg(3, "medium"), ignoreCase: true);
                await dev.SetAmbientAsync(effect, Color(2), brightness, int.Parse(Arg(4, "5")));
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

static LinuxEngineOptions LoadConfig()
{
    var opt = new LinuxEngineOptions();
    try
    {
        var xdg = Environment.GetEnvironmentVariable("XDG_CONFIG_HOME");
        var baseDir = !string.IsNullOrEmpty(xdg) ? xdg : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".config");
        var path = Path.Combine(baseDir, "halolite", "config.json");
        if (!File.Exists(path)) return opt;

        using var doc = JsonDocument.Parse(File.ReadAllText(path));
        var root = doc.RootElement;
        if (root.TryGetProperty("textColor", out var tc) && Rgb.TryParse(tc.GetString(), out var color)) opt.TextColor = color;
        if (root.TryGetProperty("preferredPlayer", out var pp)) opt.PreferredAppId = pp.GetString();
        if (root.TryGetProperty("offsetMs", out var om) && om.TryGetInt32(out var offset)) opt.OffsetMs = offset;
        if (root.TryGetProperty("syncAmbientWithAlbumColor", out var sa)) opt.SyncAmbientWithAlbumColor = sa.GetBoolean();
        if (root.TryGetProperty("syncScreenWithAlbumColor", out var ss)) opt.SyncScreenWithAlbumColor = ss.GetBoolean();
        if (root.TryGetProperty("showTitleWhenNoLyrics", out var st)) opt.ShowTitleWhenNoLyrics = st.GetBoolean();
    }
    catch { /* 配置损坏时用默认值，不拦启动 */ }
    return opt;
}
