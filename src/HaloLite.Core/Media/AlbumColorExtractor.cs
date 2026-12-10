using HaloLite.Core.Protocol;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace HaloLite.Core.Media;

/// <summary>
/// 从 SMTC 专辑封面缩略图提取主色调（原生 WinRT BitmapDecoder 缩放到 16x16，零第三方库、极低开销）。
/// </summary>
public static class AlbumColorExtractor
{
    public static async Task<Rgb?> ExtractAsync(IRandomAccessStreamReference? thumbnail)
    {
        if (thumbnail is null) return null;
        try
        {
            using var stream = await thumbnail.OpenReadAsync();
            var decoder = await BitmapDecoder.CreateAsync(stream);
            var transform = new BitmapTransform
            {
                ScaledWidth = 16,
                ScaledHeight = 16,
                InterpolationMode = BitmapInterpolationMode.Linear,
            };
            var pixelData = await decoder.GetPixelDataAsync(
                BitmapPixelFormat.Rgba8,
                BitmapAlphaMode.Ignore,
                transform,
                ExifOrientationMode.IgnoreExifOrientation,
                ColorManagementMode.DoNotColorManage);

            return PickDominantColor(pixelData.DetachPixelData());
        }
        catch
        {
            return null;
        }
    }

    /// <summary>从 RGBA 字节数组挑选饱和度与亮度均衡的主色调，适合 RGB 氛围灯与像素屏显示。</summary>
    internal static Rgb? PickDominantColor(ReadOnlySpan<byte> rgba)
    {
        if (rgba.Length < 4) return null;

        double sumR = 0, sumG = 0, sumB = 0, sumW = 0;
        double fallbackR = 0, fallbackG = 0, fallbackB = 0;
        int count = rgba.Length / 4;

        for (int i = 0; i < rgba.Length; i += 4)
        {
            byte r = rgba[i], g = rgba[i + 1], b = rgba[i + 2];
            fallbackR += r; fallbackG += g; fallbackB += b;

            int max = Math.Max(r, Math.Max(g, b));
            int min = Math.Min(r, Math.Min(g, b));
            if (max < 28) continue; // 忽略纯黑背景

            double sat = max == 0 ? 0 : (max - min) / (double)max;
            double val = max / 255.0;
            // 过滤过白/过灰像素，偏爱饱和且不过暗的颜色
            if (val > 0.96 && sat < 0.12) continue;

            double weight = (sat * sat + 0.08) * (0.35 + 0.65 * val);
            sumR += r * weight;
            sumG += g * weight;
            sumB += b * weight;
            sumW += weight;
        }

        double outR, outG, outB;
        if (sumW > 0.001)
        {
            outR = sumR / sumW;
            outG = sumG / sumW;
            outB = sumB / sumW;
        }
        else
        {
            outR = fallbackR / count;
            outG = fallbackG / count;
            outB = fallbackB / count;
        }

        // 确保颜色在硬件灯带/像素屏上足够明亮可见（最高通道至少 150）
        double peak = Math.Max(outR, Math.Max(outG, outB));
        if (peak is > 1 and < 150)
        {
            double boost = 150.0 / peak;
            outR = Math.Min(255, outR * boost);
            outG = Math.Min(255, outG * boost);
            outB = Math.Min(255, outB * boost);
        }

        return new Rgb((byte)Math.Round(outR), (byte)Math.Round(outG), (byte)Math.Round(outB));
    }
}
