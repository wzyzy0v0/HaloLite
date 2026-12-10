using HaloLite.Core.Protocol;
using StbImageSharp;

namespace HaloLite.Linux.Media;

/// <summary>
/// Linux 版专辑封面取色：StbImageSharp 解码（PNG/JPEG/BMP/GIF），
/// 块平均缩小到 16x16 后用与 Windows 版 AlbumColorExtractor 相同的主色算法挑选。
/// 选 StbImageSharp 而非 ImageSharp：纯托管、MIT 友好、无构建期许可证校验。
/// </summary>
public static class AlbumColorPicker
{
    public static Rgb? PickFromImageBytes(ReadOnlySpan<byte> imageBytes)
    {
        if (imageBytes.IsEmpty) return null;
        try
        {
            var img = ImageResult.FromMemory(imageBytes.ToArray(), ColorComponents.RedGreenBlueAlpha);
            if (img.Width <= 0 || img.Height <= 0 || img.Data is null) return null;

            // 块平均到 16x16（与 Windows 版 Resize(16,16) 的等效近似）
            const int N = 16;
            var small = new byte[N * N * 4];
            for (int ty = 0; ty < N; ty++)
            {
                int y0 = ty * img.Height / N, y1 = Math.Max(y0 + 1, (ty + 1) * img.Height / N);
                for (int tx = 0; tx < N; tx++)
                {
                    int x0 = tx * img.Width / N, x1 = Math.Max(x0 + 1, (tx + 1) * img.Width / N);
                    long r = 0, g = 0, b = 0, a = 0, cnt = 0;
                    for (int y = y0; y < y1; y++)
                    {
                        int rowBase = y * img.Width * 4;
                        for (int x = x0; x < x1; x++)
                        {
                            int i = rowBase + x * 4;
                            r += img.Data[i]; g += img.Data[i + 1]; b += img.Data[i + 2]; a += img.Data[i + 3];
                            cnt++;
                        }
                    }
                    int o = (ty * N + tx) * 4;
                    small[o] = (byte)(r / cnt); small[o + 1] = (byte)(g / cnt);
                    small[o + 2] = (byte)(b / cnt); small[o + 3] = (byte)(a / cnt);
                }
            }
            return PickDominantColor(small);
        }
        catch
        {
            return null;
        }
    }

    /// <summary>从 RGBA 字节数组挑选饱和度与亮度均衡的主色调（算法与 Windows 版一致）。</summary>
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
            if (val > 0.96 && sat < 0.12) continue; // 过滤过白/过灰像素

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
