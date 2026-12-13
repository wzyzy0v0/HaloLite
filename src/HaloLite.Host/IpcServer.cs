using System.IO.Pipes;
using System.Text;
using System.Text.Json;
using HaloLite.Core;
using HaloLite.Core.Config;
using HaloLite.Core.Hid;
using HaloLite.Core.Ipc;
using HaloLite.Core.Protocol;

namespace HaloLite.Host;

/// <summary>命名管道服务端：接收来自 WinUI 3 前端的所有查询与控制请求。</summary>
internal sealed class IpcServer(LyricsEngine engine, Func<AppSettings> getSettings, Action<AppSettings> setSettings, Action requestExit)
{
    public async Task RunAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            NamedPipeServerStream? server = null;
            try
            {
                server = new NamedPipeServerStream(HaloIpc.PipeName, PipeDirection.InOut,
                    NamedPipeServerStream.MaxAllowedServerInstances, PipeTransmissionMode.Byte, PipeOptions.Asynchronous);
                await server.WaitForConnectionAsync(ct).ConfigureAwait(false);
                var connected = server;
                server = null;
                _ = HandleClientAsync(connected, ct);
            }
            catch (OperationCanceledException) { server?.Dispose(); break; }
            catch { server?.Dispose(); await Task.Delay(200, ct).ConfigureAwait(false); }
        }
    }

    private async Task HandleClientAsync(NamedPipeServerStream pipe, CancellationToken ct)
    {
        await using (pipe)
        {
            try
            {
                using var reader = new StreamReader(pipe, HaloIpc.Utf8NoBom, detectEncodingFromByteOrderMarks: true, leaveOpen: true);
                using var writer = new StreamWriter(pipe, HaloIpc.Utf8NoBom, leaveOpen: true) { AutoFlush = true };

                var line = await reader.ReadLineAsync(ct).ConfigureAwait(false);
                if (string.IsNullOrWhiteSpace(line)) return;

                var req = JsonSerializer.Deserialize(line.TrimStart('\uFEFF'), HaloIpcJsonContext.Default.IpcRequest);
                var resp = req is null
                    ? new IpcResponse(false, "无效请求")
                    : await DispatchAsync(req).ConfigureAwait(false);

                var json = JsonSerializer.Serialize(resp, HaloIpcJsonContext.Default.IpcResponse);
                await writer.WriteLineAsync(json.AsMemory(), ct).ConfigureAwait(false);
            }
            catch (Exception ex)
            {
                try
                {
                    using var writer = new StreamWriter(pipe, HaloIpc.Utf8NoBom, leaveOpen: true) { AutoFlush = true };
                    var err = JsonSerializer.Serialize(new IpcResponse(false, ex.Message), HaloIpcJsonContext.Default.IpcResponse);
                    await writer.WriteLineAsync(err.AsMemory(), ct).ConfigureAwait(false);
                }
                catch { }
            }
        }
    }

    private async Task<IpcResponse> DispatchAsync(IpcRequest req)
    {
        try
        {
            switch (req.Action)
            {
                case "ping":
                    return new IpcResponse(true);

                case "get_state":
                    return new IpcResponse(true, Snapshot: HaloIpc.CreateSnapshot(engine));

                case "set_push":
                    engine.SetLyricsPushEnabled(req.BoolVal ?? true);
                    return new IpcResponse(true, Snapshot: HaloIpc.CreateSnapshot(engine));

                case "set_offset":
                {
                    int off = Math.Clamp(req.IntVal ?? 0, -10000, 10000);
                    var s = getSettings();
                    s.OffsetMs = off;
                    s.Save();
                    engine.SetOffset(off);
                    return new IpcResponse(true, Snapshot: HaloIpc.CreateSnapshot(engine));
                }

                case "refetch":
                    engine.RefetchLyrics();
                    return new IpcResponse(true);

                case "get_sessions":
                    return new IpcResponse(true, Sessions: engine.GetMediaSessions().ToArray());

                case "reload_settings":
                {
                    var s = AppSettings.Load();
                    setSettings(s);
                    engine.SetPreferredApp(string.IsNullOrWhiteSpace(s.PreferredAppId) ? null : s.PreferredAppId);
                    engine.UpdateOptions(o => s.ApplyTo(o), refreshScreen: true);
                    return new IpcResponse(true, Snapshot: HaloIpc.CreateSnapshot(engine));
                }

                case "get_volume":
                {
                    var vol = await engine.RunOnDeviceAsync(d => d.GetVolumeAsync()).ConfigureAwait(false);
                    return vol is { } v
                        ? new IpcResponse(true, VolumeMax: v.Maximum, VolumeCurrent: v.Current)
                        : new IpcResponse(false, "设备未连接");
                }

                case "set_volume":
                {
                    int target = Math.Clamp(req.IntVal ?? 8, 0, HaloProtocol.MaxHardwareVolume);
                    var ok = await engine.RunOnDeviceAsync(d => d.SetVolumeAsync(target)).ConfigureAwait(false);
                    return new IpcResponse(ok, ok ? null : "设置失败或未连接");
                }

                case "set_scene":
                {
                    if (!Enum.TryParse<Scene>(req.StrVal, out var scene))
                        return new IpcResponse(false, "未知场景");
                    var color = Rgb.TryParse(req.StrVal2, out var c) ? c : engine.EffectiveTextColor;
                    var ok = await engine.RunOnDeviceAsync(async d => { await d.SetSceneAsync(scene, color); return true; }).ConfigureAwait(false);
                    if (ok) engine.InvalidateScreen();
                    return new IpcResponse(ok, ok ? null : "设备未连接");
                }

                case "set_screen_color":
                {
                    if (!Rgb.TryParse(req.StrVal, out var color))
                        return new IpcResponse(false, "无效颜色");
                    var ok = await engine.RunOnDeviceAsync(async d => { await d.SetScreenColorAsync(color); return true; }).ConfigureAwait(false);
                    return new IpcResponse(ok, ok ? null : "设备未连接");
                }

                case "sync_screen_ambient":
                {
                    var color = await engine.RunOnDeviceAsync(async d =>
                    {
                        var c = await d.GetAmbientColorAsync();
                        if (c is not null) await d.SetScreenColorAsync(c.Value);
                        return c;
                    }).ConfigureAwait(false);
                    if (color is { } rgb)
                    {
                        var s = getSettings();
                        s.TextColorHex = rgb.ToString();
                        s.Save();
                        engine.UpdateOptions(o => o.TextColor = rgb, refreshScreen: false);
                        return new IpcResponse(true, ColorHex: rgb.ToString());
                    }
                    return new IpcResponse(false, "读取氛围灯颜色失败");
                }

                case "set_ambient_power":
                {
                    bool on = req.BoolVal ?? true;
                    var ok = await engine.RunOnDeviceAsync(async d => { await d.SetAmbientPowerAsync(on); return true; }).ConfigureAwait(false);
                    return new IpcResponse(ok, ok ? null : "设备未连接");
                }

                case "set_ambient":
                {
                    if (!Enum.TryParse<AmbientEffect>(req.StrVal, out var ef)) ef = AmbientEffect.Breathing;
                    if (!Enum.TryParse<AmbientBrightness>(req.StrVal2, out var br)) br = AmbientBrightness.Medium;
                    var color = Rgb.TryParse(req.StrVal3, out var c) ? c : new Rgb(0x66, 0xAF, 0xFF);
                    int speed = Math.Clamp(req.IntVal ?? 5, 1, 10);
                    var ok = await engine.RunOnDeviceAsync(async d =>
                    {
                        await d.SetAmbientAsync(ef, color, br, speed);
                        return true;
                    }).ConfigureAwait(false);
                    return new IpcResponse(ok, ok ? null : "设备未连接");
                }

                case "show_text":
                {
                    var text = req.StrVal?.Trim();
                    if (string.IsNullOrEmpty(text)) return new IpcResponse(false, "文字为空");
                    if (!Enum.TryParse<TextLayout>(req.StrVal2, out var layout)) layout = TextLayout.Center;
                    var color = Rgb.TryParse(req.StrVal3, out var c) ? c : engine.EffectiveTextColor;
                    var ok = await engine.RunOnDeviceAsync(async d => { await d.ShowTextAsync(text, layout, color); return true; }).ConfigureAwait(false);
                    if (ok) engine.InvalidateScreen();
                    return new IpcResponse(ok, ok ? null : "设备未连接");
                }

                case "sync_time":
                {
                    var res = await engine.RunOnDeviceAsync(d => d.SyncTimeAsync()).ConfigureAwait(false);
                    return res.Ok
                        ? new IpcResponse(true, Message: res.SyncedAt.ToString("yyyy-MM-dd HH:mm:ss"))
                        : new IpcResponse(false, "设备未连接或未确认时钟同步");
                }

                case "exit":
                    requestExit();
                    return new IpcResponse(true);

                default:
                    return new IpcResponse(false, $"未知操作: {req.Action}");
            }
        }
        catch (Exception ex)
        {
            return new IpcResponse(false, ex.Message);
        }
    }
}
