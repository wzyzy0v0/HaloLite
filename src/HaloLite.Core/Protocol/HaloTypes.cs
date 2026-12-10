using System.Globalization;

namespace HaloLite.Core.Protocol;

public readonly record struct Rgb(byte R, byte G, byte B)
{
    public static Rgb Parse(string hex)
    {
        if (!TryParse(hex, out var c)) throw new FormatException($"Invalid color: {hex}");
        return c;
    }

    public static bool TryParse(string? hex, out Rgb color)
    {
        color = default;
        var s = hex?.Trim().TrimStart('#');
        if (s is null || s.Length != 6 || !uint.TryParse(s, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var v))
            return false;
        color = new Rgb((byte)(v >> 16), (byte)(v >> 8), (byte)v);
        return true;
    }

    public override string ToString() => $"#{R:X2}{G:X2}{B:X2}";
}

public enum TextLayout { Left, Center, Right, Stretch, ScrollLeftToRight, ScrollRightToLeft }

public enum Scene : byte { Clock = 0, Game = 1, Work = 2, Read = 3, Cats = 4, Dogs = 5, Memes = 6, Cyber = 7, Waves = 8 }

public enum AmbientEffect : byte { Breathing = 1, ColorTide = 2, Static = 3, Ripple = 4, Flow = 5, Dynamic = 6 }

public enum AmbientBrightness : byte { Low = 0x14, Medium = 0x3C, High = 0x64 }
