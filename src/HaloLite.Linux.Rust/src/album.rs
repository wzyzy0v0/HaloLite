use crate::protocol::Rgb;

/// 专辑封面取色：JPEG（zune-jpeg）/ PNG（png crate）解码后块平均缩小到 16x16，
/// 再用与 Windows/.NET 版相同的饱和度加权主色算法挑选。其它格式（BMP/GIF/WebP）返回 None，
/// 引擎侧表现为不联动，与拿不到封面时一致。

pub fn pick_from_image_bytes(bytes: &[u8]) -> Option<Rgb> {
    if bytes.is_empty() {
        return None;
    }
    let (w, h, rgba) = decode_to_rgba(bytes)?;
    if w == 0 || h == 0 {
        return None;
    }
    let small = block_average_16(w, h, &rgba);
    pick_dominant_color(&small)
}

fn decode_to_rgba(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        decode_jpeg(bytes)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else {
        // 格式不明时两种都试一下（有些封面 URL 不带扩展名且魔数被代理改过的情况不存在，
        // 这里主要是兜底 MJPEG/渐进式等变体）
        decode_jpeg(bytes).or_else(|| decode_png(bytes))
    }
}

fn decode_jpeg(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut decoder = zune_jpeg::JpegDecoder::new(bytes);
    decoder.decode_headers().ok()?;
    let info = decoder.info()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let pixels = decoder.decode().ok()?;
    // zune-jpeg 默认输出 RGB（灰度图为单通道）
    let channels = if pixels.len() == w * h { 1 } else if pixels.len() == w * h * 3 { 3 } else if pixels.len() == w * h * 4 { 4 } else { return None; };
    let mut rgba = Vec::with_capacity(w * h * 4);
    for px in pixels.chunks_exact(channels) {
        match channels {
            1 => rgba.extend_from_slice(&[px[0], px[0], px[0], 255]),
            3 => rgba.extend_from_slice(&[px[0], px[1], px[2], 255]),
            _ => rgba.extend_from_slice(px),
        }
    }
    Some((w, h, rgba))
}

fn decode_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut decoder = png::Decoder::new(bytes);
    // 统一展开到 8 位 RGB/RGBA/灰度，省去逐格式处理
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = (reader.info().width as usize, reader.info().height as usize);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).ok()?;
    buf.truncate(frame.buffer_size());
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None, // EXPAND 后不应出现
    };
    if buf.len() < w * h * channels {
        return None;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for px in buf[..w * h * channels].chunks_exact(channels) {
        match channels {
            1 => rgba.extend_from_slice(&[px[0], px[0], px[0], 255]),
            2 => rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]),
            3 => rgba.extend_from_slice(&[px[0], px[1], px[2], 255]),
            _ => rgba.extend_from_slice(px),
        }
    }
    Some((w, h, rgba))
}

/// 块平均到 16x16（与 .NET 版 AlbumColorPicker 一致）。
fn block_average_16(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    const N: usize = 16;
    let mut small = vec![0u8; N * N * 4];
    for ty in 0..N {
        let y0 = ty * height / N;
        let y1 = ((ty + 1) * height / N).max(y0 + 1);
        for tx in 0..N {
            let x0 = tx * width / N;
            let x1 = ((tx + 1) * width / N).max(x0 + 1);
            let (mut r, mut g, mut b, mut a, mut cnt) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for y in y0..y1.min(height) {
                let row = y * width * 4;
                for x in x0..x1.min(width) {
                    let i = row + x * 4;
                    r += rgba[i] as u64;
                    g += rgba[i + 1] as u64;
                    b += rgba[i + 2] as u64;
                    a += rgba[i + 3] as u64;
                    cnt += 1;
                }
            }
            if cnt == 0 { continue; }
            let o = (ty * N + tx) * 4;
            small[o] = (r / cnt) as u8;
            small[o + 1] = (g / cnt) as u8;
            small[o + 2] = (b / cnt) as u8;
            small[o + 3] = (a / cnt) as u8;
        }
    }
    small
}

/// 从 RGBA 字节挑选饱和度与亮度均衡的主色（算法与 Windows/.NET 版逐行一致）。
pub fn pick_dominant_color(rgba: &[u8]) -> Option<Rgb> {
    if rgba.len() < 4 {
        return None;
    }
    let (mut sr, mut sg, mut sb, mut sw) = (0.0f64, 0.0, 0.0, 0.0);
    let (mut fr, mut fg, mut fb) = (0.0f64, 0.0, 0.0);
    let count = (rgba.len() / 4) as f64;

    for px in rgba.chunks_exact(4) {
        let (r, g, b) = (px[0], px[1], px[2]);
        fr += r as f64; fg += g as f64; fb += b as f64;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if max < 28 { continue; } // 忽略纯黑背景
        let sat = if max == 0 { 0.0 } else { (max - min) as f64 / max as f64 };
        let val = max as f64 / 255.0;
        if val > 0.96 && sat < 0.12 { continue; } // 过滤过白/过灰
        let w = (sat * sat + 0.08) * (0.35 + 0.65 * val);
        sr += r as f64 * w; sg += g as f64 * w; sb += b as f64 * w; sw += w;
    }

    let (mut or, mut og, mut ob) = if sw > 0.001 {
        (sr / sw, sg / sw, sb / sw)
    } else {
        (fr / count, fg / count, fb / count)
    };

    // 确保在硬件灯带/像素屏上足够明亮（最高通道至少 150）
    let peak = or.max(og).max(ob);
    if peak > 1.0 && peak < 150.0 {
        let boost = 150.0 / peak;
        or = (or * boost).min(255.0);
        og = (og * boost).min(255.0);
        ob = (ob * boost).min(255.0);
    }
    Some(Rgb { r: or.round() as u8, g: og.round() as u8, b: ob.round() as u8 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_red_png_picks_red() {
        // 用 png crate 现场编码一张 32x32 纯红 PNG 再解码取色
        let mut data = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut data, 32, 32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let pixels: Vec<u8> = (0..32 * 32).flat_map(|_| [200u8, 30, 30]).collect();
            writer.write_image_data(&pixels).unwrap();
        }
        let c = pick_from_image_bytes(&data).unwrap();
        assert!(c.r > 180 && c.g < 60 && c.b < 60, "got {c}");
    }

    #[test]
    fn garbage_bytes_return_none() {
        assert!(pick_from_image_bytes(&[1, 2, 3, 4]).is_none());
        assert!(pick_from_image_bytes(&[]).is_none());
    }
}
