use crate::config::AppSettings;
use crate::http::{get_text, url_encode};
use crate::protocol::{fits_screen, MAX_TEXT_BYTES, MAX_TEXT_CHARS};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub const BLANK_PLACEHOLDER: &str = "...";
const LAST_LINE_CHUNK_MS: i32 = 3000;
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub start_ms: i32,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct LyricSegment {
    pub start_ms: i32,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct LyricsResult {
    pub lines: Vec<LyricLine>,
    pub source: String,
}

/// 标准 SHA-1 实现（35 行零依赖，确保缓存文件名与 C# 版 100% 互通）。
fn sha1_hex16(input: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for i in 0..80 {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(w[i]);
            e = d; d = c; c = b.rotate_left(30); b = a; a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    format!("{:08X}{:08X}", h[0], h[1])
}

fn cache_key(title: &str, artist: &str) -> String {
    let raw = format!("{}|{}", title, artist).to_lowercase();
    sha1_hex16(raw.as_bytes())
}

pub fn invalidate_cache(title: &str, artist: &str) {
    let dir = AppSettings::cache_dir();
    let key = cache_key(title, artist);
    let _ = fs::remove_file(dir.join(format!("{key}.lrc")));
    let _ = fs::remove_file(dir.join(format!("{key}.none")));
}

pub fn get_lyrics(title: &str, artist: &str, album: &str, duration_ms: i64) -> Option<LyricsResult> {
    let dir: PathBuf = AppSettings::cache_dir();
    let _ = fs::create_dir_all(&dir);
    let key = cache_key(title, artist);
    let lrc_path = dir.join(format!("{key}.lrc"));
    let none_path = dir.join(format!("{key}.none"));

    if let Ok(cached) = fs::read_to_string(&lrc_path) {
        let lines = parse_lrc(&cached);
        if !lines.is_empty() {
            let src = read_source_tag(&cached);
            return Some(LyricsResult { lines, source: format!("{src}(缓存)") });
        }
    }
    if let Ok(meta) = fs::metadata(&none_path) {
        if let Ok(modified) = meta.modified() {
            if SystemTime::now().duration_since(modified).unwrap_or_default() < NEGATIVE_CACHE_TTL {
                return None;
            }
        }
    }

    let sources: [(&str, fn(&str, &str, &str, i64) -> Option<String>); 3] = [
        ("Netease", fetch_netease),
        ("QQMusic", fetch_qqmusic),
        ("LRCLIB", fetch_lrclib),
    ];

    for (name, fetcher) in sources {
        if let Some(lrc) = fetcher(title, artist, album, duration_ms) {
            let lines = parse_lrc(&lrc);
            if !lines.is_empty() {
                let _ = fs::write(&lrc_path, format!("[re:HaloLite:{name}]\n{lrc}"));
                let _ = fs::remove_file(&none_path);
                return Some(LyricsResult { lines, source: name.to_string() });
            }
        }
    }

    let _ = fs::write(&none_path, format!("{title} - {artist}"));
    None
}

fn read_source_tag(cached: &str) -> &str {
    const PREFIX: &str = "[re:HaloLite:";
    if let Some(rest) = cached.strip_prefix(PREFIX) {
        if let Some(end) = rest.find(']') {
            return &rest[..end];
        }
    }
    "缓存"
}

fn fetch_netease(title: &str, artist: &str, _album: &str, duration_ms: i64) -> Option<String> {
    let keyword = if artist.is_empty() { title.to_string() } else { format!("{title} {artist}") };
    let path = format!("/api/search/get?s={}&type=1&limit=5&offset=0", url_encode(&keyword));
    let body = get_text(true, "music.163.com", &path, "Referer: https://music.163.com/\r\n", 6000)?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let songs = v.pointer("/result/songs")?.as_array()?;
    let best_id = pick_best_song(songs, title, artist, duration_ms, |s| {
        let id = s.get("id")?.as_i64()?.to_string();
        let name = s.get("name").and_then(|x| x.as_str()).unwrap_or("");
        let art = s.pointer("/artists/0/name").and_then(|x| x.as_str()).unwrap_or("");
        let dur = s.get("duration").and_then(|x| x.as_i64()).unwrap_or(0);
        Some((id, name, art, dur))
    })?;

    let lrc_path = format!("/api/song/lyric?id={best_id}&lv=1&kv=1&tv=-1");
    let lrc_body = get_text(true, "music.163.com", &lrc_path, "Referer: https://music.163.com/\r\n", 6000)?;
    let lv: Value = serde_json::from_str(&lrc_body).ok()?;
    lv.pointer("/lrc/lyric")?.as_str().map(|s| s.to_string())
}

fn fetch_qqmusic(title: &str, artist: &str, _album: &str, duration_ms: i64) -> Option<String> {
    let keyword = if artist.is_empty() { title.to_string() } else { format!("{title} {artist}") };
    let path = format!("/soso/fcgi-bin/client_search_cp?w={}&p=1&n=5&format=json", url_encode(&keyword));
    let body = get_text(true, "c.y.qq.com", &path, "Referer: https://y.qq.com/\r\n", 6000)?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let songs = v.pointer("/data/song/list")?.as_array()?;
    let best_mid = pick_best_song(songs, title, artist, duration_ms, |s| {
        let mid = s.get("songmid")?.as_str()?.to_string();
        let name = s.get("songname").and_then(|x| x.as_str()).unwrap_or("");
        let art = s.pointer("/singer/0/name").and_then(|x| x.as_str()).unwrap_or("");
        let dur = s.get("interval").and_then(|x| x.as_i64()).unwrap_or(0) * 1000;
        Some((mid, name, art, dur))
    })?;

    let lrc_path = format!("/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={best_mid}&format=json&nobase64=1");
    let lrc_body = get_text(true, "c.y.qq.com", &lrc_path, "Referer: https://y.qq.com/\r\n", 6000)?;
    let lv: Value = serde_json::from_str(&lrc_body).ok()?;
    let raw = lv.get("lyric")?.as_str()?;
    if raw.trim_start().starts_with('[') {
        Some(raw.to_string())
    } else {
        decode_base64_utf8(raw)
    }
}

fn fetch_lrclib(title: &str, artist: &str, album: &str, duration_ms: i64) -> Option<String> {
    let mut path = format!("/api/get?track_name={}&artist_name={}", url_encode(title), url_encode(artist));
    if !album.is_empty() {
        path.push_str(&format!("&album_name={}", url_encode(album)));
    }
    if duration_ms > 0 {
        path.push_str(&format!("&duration={}", duration_ms / 1000));
    }
    let body = get_text(true, "lrclib.net", &path, "", 6000)?;
    let v: Value = serde_json::from_str(&body).ok()?;
    v.get("syncedLyrics")?.as_str().map(|s| s.to_string())
}

fn pick_best_song<'a, F>(songs: &'a [Value], title: &str, artist: &str, dur_ms: i64, extract: F) -> Option<String>
where
    F: Fn(&'a Value) -> Option<(String, &'a str, &'a str, i64)>,
{
    let t_low = title.to_lowercase();
    let a_low = artist.to_lowercase();
    let mut best: Option<(i32, String)> = None;
    for s in songs {
        let Some((id, name, art, d)) = extract(s) else { continue; };
        let mut score = 0;
        let nl = name.to_lowercase();
        let al = art.to_lowercase();
        if nl == t_low { score += 50; } else if nl.contains(&t_low) || t_low.contains(&nl) { score += 25; }
        if !a_low.is_empty() && (al == a_low || a_low.contains(&al) || al.contains(&a_low)) { score += 30; }
        if dur_ms > 0 && d > 0 {
            let diff = (dur_ms - d).abs();
            if diff <= 3000 { score += 20; } else if diff <= 8000 { score += 10; }
        }
        if best.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

fn decode_base64_utf8(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in s.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    String::from_utf8(out).ok()
}

/// 标准 LRC 解析器（支持 [mm:ss.xx] / [mm:ss.xxx] 及同行多时间戳）。
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw_line in lrc.lines() {
        let mut s = raw_line.trim();
        let mut times = Vec::new();
        while s.starts_with('[') {
            let Some(close) = s.find(']') else { break; };
            let tag = &s[1..close];
            if let Some(ms) = parse_lrc_timestamp(tag) {
                times.push(ms);
                s = &s[close + 1..];
            } else {
                // 元数据标签如 [ti:xxx]，跳过整行
                times.clear();
                break;
            }
        }
        if times.is_empty() {
            continue;
        }
        let text = s.trim().to_string();
        for ms in times {
            lines.push(LyricLine { start_ms: ms, text: text.clone() });
        }
    }
    lines.sort_by_key(|l| l.start_ms);
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<i32> {
    let colon = tag.find(':')?;
    let mins: i32 = tag[..colon].trim().parse().ok()?;
    let sec_part = tag[colon + 1..].trim();
    let (secs, ms) = if let Some(dot) = sec_part.find('.').or_else(|| sec_part.find(':')) {
        let s: i32 = sec_part[..dot].parse().ok()?;
        let frac = &sec_part[dot + 1..];
        let f: i32 = frac.parse().ok()?;
        let millis = match frac.len() {
            1 => f * 100,
            2 => f * 10,
            3 => f,
            _ => f / 10i32.pow((frac.len() - 3) as u32),
        };
        (s, millis)
    } else {
        (sec_part.parse().ok()?, 0)
    };
    Some(mins * 60_000 + secs * 1000 + ms)
}

/// 16 字语义拆段器（与 C# LyricSplitter 保持一致）。
pub fn split_line(text: &str) -> Vec<String> {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return Vec::new();
    }
    if fits_screen(&normalized) {
        return vec![normalized];
    }

    let tokens = tokenize(&normalized);
    let total_chars: usize = tokens.iter().map(|t| t.chars).sum();
    let chunks = (total_chars + MAX_TEXT_CHARS - 1) / MAX_TEXT_CHARS;
    let target = (total_chars + chunks - 1) / chunks;

    let mut result = Vec::new();
    let mut current = String::new();
    let mut cur_chars = 0usize;
    let mut cur_bytes = 0usize;

    let flush = |cur: &mut String, cc: &mut usize, cb: &mut usize, res: &mut Vec<String>| {
        let t = cur.trim();
        if !t.is_empty() {
            res.push(t.to_string());
        }
        cur.clear();
        *cc = 0;
        *cb = 0;
    };

    for tok in tokens {
        if tok.chars > MAX_TEXT_CHARS || tok.bytes > MAX_TEXT_BYTES {
            flush(&mut current, &mut cur_chars, &mut cur_bytes, &mut result);
            result.extend(hard_split(&tok.text));
            continue;
        }
        let mut piece = if tok.space_before && !current.is_empty() {
            format!(" {}", tok.text)
        } else {
            tok.text.clone()
        };
        let mut p_chars = piece.chars().count();
        let mut p_bytes = piece.len();

        let overflow = cur_chars + p_chars > MAX_TEXT_CHARS || cur_bytes + p_bytes > MAX_TEXT_BYTES;
        if !current.is_empty() && (overflow || cur_chars >= target) {
            flush(&mut current, &mut cur_chars, &mut cur_bytes, &mut result);
            piece = tok.text;
            p_chars = tok.chars;
            p_bytes = tok.bytes;
        }
        current.push_str(&piece);
        cur_chars += p_chars;
        cur_bytes += p_bytes;
    }
    flush(&mut current, &mut cur_chars, &mut cur_bytes, &mut result);
    result
}

pub fn build_segments(lines: &[LyricLine]) -> Vec<LyricSegment> {
    let mut segs = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let parts = split_line(&line.text);
        if parts.is_empty() {
            segs.push(LyricSegment { start_ms: line.start_ms, text: BLANK_PLACEHOLDER.to_string() });
            continue;
        }
        if parts.len() == 1 {
            segs.push(LyricSegment { start_ms: line.start_ms, text: parts[0].clone() });
            continue;
        }
        let dur = if i + 1 < lines.len() {
            (lines[i + 1].start_ms - line.start_ms).max(0)
        } else {
            LAST_LINE_CHUNK_MS * (parts.len() as i32)
        };
        let total: usize = parts.iter().map(|p| p.chars().count()).sum();
        let mut t = line.start_ms as f64;
        for p in parts {
            let len = p.chars().count();
            segs.push(LyricSegment { start_ms: t as i32, text: p });
            t += (dur as f64) * (len as f64 / total.max(1) as f64);
        }
    }
    segs
}

pub fn locate(segs: &[LyricSegment], pos_ms: i32) -> (Option<usize>, Option<i32>) {
    let (mut lo, mut hi) = (0isize, segs.len() as isize - 1);
    let mut idx: Option<usize> = None;
    while lo <= hi {
        let mid = ((lo + hi) / 2) as usize;
        if segs[mid].start_ms <= pos_ms {
            idx = Some(mid);
            lo = mid as isize + 1;
        } else {
            hi = mid as isize - 1;
        }
    }
    let next_idx = idx.map(|i| i + 1).unwrap_or(0);
    let next_ms = if next_idx < segs.len() { Some(segs[next_idx].start_ms - pos_ms) } else { None };
    (idx, next_ms)
}

struct Token { text: String, chars: usize, bytes: usize, space_before: bool }

fn is_punct(c: char) -> bool {
    matches!(c, ',' | '.' | '!' | '?' | ';' | ':' | '，' | '。' | '！' | '？' | '；' | '：' | '、' | ')' | '）' | '”' | '’' | '》' | '」' | '-')
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut word = String::new();
    let mut space_before = false;
    let mut pending_space = false;

    let end_word = |w: &mut String, sb: bool, toks: &mut Vec<Token>| {
        if w.is_empty() { return; }
        let s = std::mem::take(w);
        let chars = s.chars().count();
        let bytes = s.len();
        toks.push(Token { text: s, chars, bytes, space_before: sb });
    };

    for c in text.chars() {
        if c.is_whitespace() {
            end_word(&mut word, space_before, &mut tokens);
            pending_space = true;
            continue;
        }
        let is_latin = ((c as u32) < 0x2E80 && c.is_alphanumeric()) || c == '\'';
        if is_punct(c) && !pending_space && (!word.is_empty() || !tokens.is_empty()) {
            if !word.is_empty() {
                word.push(c);
            } else if let Some(last) = tokens.last_mut() {
                last.text.push(c);
                last.chars += 1;
                last.bytes += c.len_utf8();
            }
            continue;
        }
        if is_latin {
            if word.is_empty() {
                space_before = pending_space;
                pending_space = false;
            }
            word.push(c);
            continue;
        }
        end_word(&mut word, space_before, &mut tokens);
        tokens.push(Token { text: c.to_string(), chars: 1, bytes: c.len_utf8(), space_before: pending_space });
        pending_space = false;
    }
    end_word(&mut word, space_before, &mut tokens);
    tokens
}

fn hard_split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cc = 0usize;
    let mut cb = 0usize;
    for c in s.chars() {
        if cc + 1 > MAX_TEXT_CHARS || cb + c.len_utf8() > MAX_TEXT_BYTES {
            out.push(std::mem::take(&mut cur));
            cc = 0; cb = 0;
        }
        cur.push(c);
        cc += 1;
        cb += c.len_utf8();
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
