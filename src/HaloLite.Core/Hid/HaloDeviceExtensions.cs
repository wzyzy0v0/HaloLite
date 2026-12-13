using HaloLite.Core.Protocol;

namespace HaloLite.Core.Hid;

/// <summary>常用操作的便捷封装。</summary>
public static class HaloDeviceExtensions
{
    public static Task ShowTextAsync(this HaloDevice d, string text, TextLayout layout, Rgb color) =>
        d.SendAsync(HaloProtocol.TextLayout(layout, color), HaloProtocol.Text(text));

    public static Task SetSceneAsync(this HaloDevice d, Scene scene, Rgb color) =>
        d.SendAsync(HaloProtocol.Scene(scene, color));

    public static Task SetScreenColorAsync(this HaloDevice d, Rgb color) =>
        d.SendAsync(HaloProtocol.ScreenColor(color));

    public static async Task SetAmbientAsync(this HaloDevice d, AmbientEffect effect, Rgb color, AmbientBrightness brightness, int speed)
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

    public static Task SetAmbientPowerAsync(this HaloDevice d, bool on) =>
        d.SendAsync(HaloProtocol.AmbientPower(on));

    public static async Task<(int Maximum, int Current)?> GetVolumeAsync(this HaloDevice d)
    {
        var resp = await d.QueryAsync(HaloProtocol.VolumeQuery()).ConfigureAwait(false);
        return resp is not null && HaloProtocol.TryParseVolume(resp, out var max, out var cur) ? (max, cur) : null;
    }

    /// <summary>设置音量并重新查询校验（0x67 的回包格式不可靠，协议文档建议回读）。</summary>
    public static async Task<bool> SetVolumeAsync(this HaloDevice d, int volume)
    {
        await d.SendAsync(HaloProtocol.VolumeSet(volume)).ConfigureAwait(false);
        var v = await d.GetVolumeAsync().ConfigureAwait(false);
        return v?.Current == volume;
    }

    public static async Task<Rgb?> GetAmbientColorAsync(this HaloDevice d)
    {
        var resp = await d.QueryAsync(HaloProtocol.AmbientQuery()).ConfigureAwait(false);
        return resp is not null && HaloProtocol.TryParseAmbient(resp, out var c) ? c : null;
    }

    /// <summary>"同步灯光颜色"：读取氛围灯 RGB，再设为屏幕主题色。</summary>
    public static async Task<bool> SyncScreenColorWithAmbientAsync(this HaloDevice d)
    {
        var c = await d.GetAmbientColorAsync().ConfigureAwait(false);
        if (c is null) return false;
        await d.SetScreenColorAsync(c.Value).ConfigureAwait(false);
        return true;
    }

    /// <summary>同步本地时间到音响硬件时钟（0x77），返回设备是否确认成功。</summary>
    public static async Task<(bool Ok, DateTime SyncedAt)> SyncTimeAsync(this HaloDevice d, DateTime? time = null)
    {
        var now = time ?? DateTime.Now;
        var resp = await d.QueryAsync(HaloProtocol.TimeSync(now)).ConfigureAwait(false);
        return (resp is not null && HaloProtocol.TryParseTimeSyncAck(resp), now);
    }
}
