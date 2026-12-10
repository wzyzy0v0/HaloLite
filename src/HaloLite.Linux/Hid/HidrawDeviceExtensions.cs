using HaloLite.Core.Protocol;

namespace HaloLite.Linux.Hid;

/// <summary>与 Windows 版 HaloDeviceExtensions 一一对应的便捷封装（作用于 HidrawDevice）。</summary>
public static class HidrawDeviceExtensions
{
    public static Task ShowTextAsync(this HidrawDevice d, string text, TextLayout layout, Rgb color) =>
        d.SendAsync(HaloProtocol.TextLayout(layout, color), HaloProtocol.Text(text));

    public static Task SetSceneAsync(this HidrawDevice d, Scene scene, Rgb color) =>
        d.SendAsync(HaloProtocol.Scene(scene, color));

    public static Task SetScreenColorAsync(this HidrawDevice d, Rgb color) =>
        d.SendAsync(HaloProtocol.ScreenColor(color));

    /// <summary>设置氛围灯；区段 ID 未知时先查询探测（A160=0x20 / A106=0x13），与 Windows 版 v1.0.2+ 行为一致。</summary>
    public static async Task SetAmbientAsync(this HidrawDevice d, AmbientEffect effect, Rgb color, AmbientBrightness brightness, int speed)
    {
        if (d.AmbientZoneId is null)
        {
            var q = await d.QueryAsync(HaloProtocol.AmbientQuery()).ConfigureAwait(false);
            if (q is not null && HaloProtocol.TryParseAmbientInfo(q, out var zid, out _))
                d.AmbientZoneId = zid;
            else
                d.AmbientZoneId = 0x20;
        }
        await d.SendAsync(HaloProtocol.Ambient(effect, color, brightness, speed, d.AmbientZoneId.Value)).ConfigureAwait(false);
    }

    public static Task SetAmbientPowerAsync(this HidrawDevice d, bool on) =>
        d.SendAsync(HaloProtocol.AmbientPower(on));

    public static async Task<(int Maximum, int Current)?> GetVolumeAsync(this HidrawDevice d)
    {
        var resp = await d.QueryAsync(HaloProtocol.VolumeQuery()).ConfigureAwait(false);
        return resp is not null && HaloProtocol.TryParseVolume(resp, out var max, out var cur) ? (max, cur) : null;
    }

    /// <summary>设置音量并重新查询校验（与 Windows 版一致）。</summary>
    public static async Task<bool> SetVolumeAsync(this HidrawDevice d, int volume)
    {
        await d.SendAsync(HaloProtocol.VolumeSet(volume)).ConfigureAwait(false);
        var v = await d.GetVolumeAsync().ConfigureAwait(false);
        return v?.Current == volume;
    }

    public static async Task<Rgb?> GetAmbientColorAsync(this HidrawDevice d)
    {
        var resp = await d.QueryAsync(HaloProtocol.AmbientQuery()).ConfigureAwait(false);
        return resp is not null && HaloProtocol.TryParseAmbient(resp, out var c) ? c : null;
    }

    /// <summary>"同步灯光颜色"：读取氛围灯 RGB，再设为屏幕主题色。</summary>
    public static async Task<bool> SyncScreenColorWithAmbientAsync(this HidrawDevice d)
    {
        var c = await d.GetAmbientColorAsync().ConfigureAwait(false);
        if (c is null) return false;
        await d.SetScreenColorAsync(c.Value).ConfigureAwait(false);
        return true;
    }
}
