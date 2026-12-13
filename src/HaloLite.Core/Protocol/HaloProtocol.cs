using System.Text;

namespace HaloLite.Core.Protocol;

/// <summary>
/// 花再 Halo PixelBar HID 报文构造。纯函数、无 IO，便于单测。
/// 协议来源：Seraph310/halo-pixelbar-mcp (MIT) 的 PROTOCOL_NOTES.md 与 halo_core.py。
/// 帧格式：2E AA ED cmd lenHi lenLo payload... checksum 0-padding（共 64 字节）。
/// 首字节 0x2E 同时是 HID Report ID；校验和 = 从 AA 起所有字节之和 mod 256。
/// </summary>
public static class HaloProtocol
{
    public const ushort VendorId = 0x2D99;
    /// <summary>MCP 文档记录为 A106；实测本机设备为 A160。两者都接受。</summary>
    public static readonly ushort[] ProductIds = [0xA160, 0xA106];
    public const int InterfaceNumber = 4;
    public const ushort UsagePage = 0xFF14;
    public const ushort Usage = 0x01;
    public const int PacketLength = 64;
    public const byte DeviceType = 0xED;
    public const int MaxHardwareVolume = 16;
    public const int MaxTextChars = 16;
    public const int MaxTextBytes = 48;

    public const byte CmdAmbientQuery = 0x6A;
    public const byte CmdAmbientSet = 0x6B;
    public const byte CmdTimeSync = 0x77;
    public const byte CmdVolumeQuery = 0x66;
    public const byte CmdVolumeSet = 0x67;
    public const byte CmdTextSet = 0xE8;
    public const byte CmdPixelSet = 0xEF;

    /// <summary>灯光命令需要连发 3 次、间隔约 30ms 才能可见生效。</summary>
    public const int AmbientRepetitions = 3;
    public static readonly TimeSpan AmbientRepeatDelay = TimeSpan.FromMilliseconds(30);

    public static byte[] BuildPacket(byte command, ReadOnlySpan<byte> payload)
    {
        if (payload.Length + 7 > PacketLength)
            throw new ArgumentException($"Payload too large: {payload.Length} bytes", nameof(payload));

        var packet = new byte[PacketLength];
        packet[0] = 0x2E;
        packet[1] = 0xAA;
        packet[2] = DeviceType;
        packet[3] = command;
        packet[4] = (byte)(payload.Length >> 8);
        packet[5] = (byte)payload.Length;
        payload.CopyTo(packet.AsSpan(6));

        int end = 6 + payload.Length;
        int sum = 0;
        for (int i = 1; i < end; i++) sum += packet[i];
        packet[end] = (byte)sum;
        return packet;
    }

    // ---------- 屏幕文字 ----------

    /// <summary>按 16 字 / 48 字节截断，保证不切断 UTF-8 字符（按 Rune 计数）。</summary>
    public static byte[] TruncateUtf8(string text)
    {
        text = text.Trim();
        var sb = new StringBuilder();
        int chars = 0, bytes = 0;
        foreach (var rune in text.EnumerateRunes())
        {
            int n = rune.Utf8SequenceLength;
            if (chars + 1 > MaxTextChars || bytes + n > MaxTextBytes) break;
            sb.Append(rune.ToString());
            chars++;
            bytes += n;
        }
        return Encoding.UTF8.GetBytes(sb.ToString());
    }

    /// <summary>判断文字是否能一次完整显示。</summary>
    public static bool FitsScreen(string text)
    {
        int chars = 0, bytes = 0;
        foreach (var rune in text.Trim().EnumerateRunes())
        {
            chars++;
            bytes += rune.Utf8SequenceLength;
            if (chars > MaxTextChars || bytes > MaxTextBytes) return false;
        }
        return true;
    }

    public static byte[] Text(string text)
    {
        if (string.IsNullOrWhiteSpace(text))
            throw new ArgumentException("Text cannot be empty", nameof(text));
        var utf8 = TruncateUtf8(text);
        var payload = new byte[2 + utf8.Length];
        payload[0] = 0x00;
        payload[1] = (byte)utf8.Length;
        utf8.CopyTo(payload, 2);
        return BuildPacket(CmdTextSet, payload);
    }

    /// <summary>切到"自定义文字"模式并设置布局/颜色。显示文字前先发它。</summary>
    public static byte[] TextLayout(TextLayout layout, Rgb color)
    {
        var (scroll, mode) = layout switch
        {
            Protocol.TextLayout.Left => (0, 0),
            Protocol.TextLayout.Center => (0, 1),
            Protocol.TextLayout.Right => (0, 2),
            Protocol.TextLayout.Stretch => (0, 3),
            Protocol.TextLayout.ScrollLeftToRight => (1, 0),
            Protocol.TextLayout.ScrollRightToLeft => (1, 1),
            _ => throw new ArgumentOutOfRangeException(nameof(layout)),
        };
        return BuildPacket(CmdPixelSet, [0x01, color.R, color.G, color.B, 0x00, 0x02, (byte)scroll, (byte)mode, 0xFF]);
    }

    // ---------- 屏幕场景 / 颜色 ----------

    public static byte[] Scene(Scene scene, Rgb color) =>
        BuildPacket(CmdPixelSet, [0x02, color.R, color.G, color.B, 0x00, 0x01, (byte)scene, 0xFF, 0xFF]);

    public static byte[] ScreenColor(Rgb color) =>
        BuildPacket(CmdPixelSet, [0x03, color.R, color.G, color.B, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);

    // ---------- 氛围灯 ----------

    /// <summary>氛围灯控制包。A160 使用区段 0x20，A106 使用 0x13。</summary>
    public static byte[] Ambient(AmbientEffect effect, Rgb color, AmbientBrightness brightness, int speed, byte zoneId = 0x20)
    {
        if (speed is < 1 or > 10) throw new ArgumentOutOfRangeException(nameof(speed), "Speed must be 1-10");
        return BuildPacket(CmdAmbientSet, [zoneId, (byte)effect, color.R, color.G, color.B, (byte)brightness, (byte)speed]);
    }

    public static byte[] AmbientPower(bool on) =>
        BuildPacket(CmdAmbientSet, [0x00, 0x00, 0x00, 0x00, on ? (byte)1 : (byte)0, 0xFF, 0xFF]);

    public static byte[] AmbientQuery() => BuildPacket(CmdAmbientQuery, []);

    // ---------- 硬件音量 ----------

    public static byte[] VolumeQuery() => BuildPacket(CmdVolumeQuery, []);

    public static byte[] VolumeSet(int volume)
    {
        if (volume is < 0 or > MaxHardwareVolume)
            throw new ArgumentOutOfRangeException(nameof(volume), $"Volume must be 0-{MaxHardwareVolume}");
        return BuildPacket(CmdVolumeSet, [(byte)volume]);
    }

    // ---------- 时钟同步 ----------

    /// <summary>同步系统时间到音响内部 RTC（0x77，9 字节载荷：年大端2B + 月 + 日 + 时 + 分 + 秒 + 00 01）。</summary>
    public static byte[] TimeSync(DateTime localTime)
    {
        ushort year = (ushort)Math.Clamp(localTime.Year, 2000, 2099);
        return BuildPacket(CmdTimeSync, [
            (byte)(year >> 8),
            (byte)(year & 0xFF),
            (byte)localTime.Month,
            (byte)localTime.Day,
            (byte)localTime.Hour,
            (byte)localTime.Minute,
            (byte)localTime.Second,
            0x00,
            0x01,
        ]);
    }

    public static bool TryParseTimeSyncAck(ReadOnlySpan<byte> report) =>
        TryParseResponse(report, CmdTimeSync, out var p) && p.Length >= 1 && p[0] == 0x01;

    public static bool IsAmbientSet(ReadOnlySpan<byte> packet) =>
        packet.Length > 3 && packet[0] == 0x2E && packet[1] == 0xAA && packet[2] == DeviceType && packet[3] == CmdAmbientSet;

    // ---------- 响应解析 ----------

    /// <summary>解析设备响应帧 2F BB EC cmd lenHi lenLo payload...，返回 payload。</summary>
    public static bool TryParseResponse(ReadOnlySpan<byte> report, byte command, out ReadOnlySpan<byte> payload)
    {
        payload = default;
        if (report.Length < 7 || report[0] != 0x2F || report[1] != 0xBB || report[2] != 0xEC || report[3] != command)
            return false;
        int len = (report[4] << 8) | report[5];
        if (report.Length < 7 + len) return false;
        payload = report.Slice(6, len);
        return true;
    }

    public static bool TryParseVolume(ReadOnlySpan<byte> report, out int maximum, out int current)
    {
        maximum = current = 0;
        if (!TryParseResponse(report, CmdVolumeQuery, out var p) || p.Length < 2) return false;
        maximum = p[0];
        current = p[1];
        return true;
    }

    /// <summary>解析 0x6A 灯光查询响应：返回区段 ID（0x20/0x13）与当前可用 RGB 颜色。</summary>
    public static bool TryParseAmbient(ReadOnlySpan<byte> report, out Rgb color) =>
        TryParseAmbientInfo(report, out _, out color);

    public static bool TryParseAmbientInfo(ReadOnlySpan<byte> report, out byte zoneId, out Rgb color)
    {
        zoneId = 0x20;
        color = default;
        if (!TryParseResponse(report, CmdAmbientQuery, out var p) || p.Length < 5) return false;
        zoneId = p[0];

        // 完整 44 字节表格式：zoneId, activeEffect, [effect, R, G, B, brightness, speed] * N
        if (p.Length >= 8)
        {
            byte activeEffect = p[1];
            Rgb? fallback = null;
            for (int i = 2; i + 5 < p.Length; i += 6)
            {
                byte eff = p[i];
                var rgb = new Rgb(p[i + 1], p[i + 2], p[i + 3]);
                if (eff == activeEffect && (rgb.R != 0 || rgb.G != 0 || rgb.B != 0))
                {
                    color = rgb;
                    return true;
                }
                if (eff is 1 or 3 && fallback is null && (rgb.R != 0 || rgb.G != 0 || rgb.B != 0))
                    fallback = rgb;
            }
            if (fallback is { } fb) { color = fb; return true; }
        }

        // 旧短包回退：zoneId, effect, R, G, B
        color = new Rgb(p[2], p[3], p[4]);
        return true;
    }
}
