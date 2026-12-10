using System.Globalization;
using System.Text;
using HaloLite.Core.Protocol;

namespace HaloLite.Core.Lyrics;

public readonly record struct LyricLine(int StartMs, string Text);

/// <summary>屏幕上显示的一段（长歌词行拆分后的子段）。</summary>
public readonly record struct LyricSegment(int StartMs, string Text);

/// <summary>把歌词行转换为适合 16 字屏幕的显示段，并做时间查找。纯函数，可单测。</summary>
public static class LyricSplitter
{
    public const string BlankPlaceholder = "...";
    private const int LastLineChunkMs = 3000;

    /// <summary>将一行文本拆成若干段，每段都能完整显示；尽量均衡、不拆英文单词。</summary>
    public static List<string> Split(string text)
    {
        text = string.Join(' ', text.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries));
        if (text.Length == 0) return [];
        if (HaloProtocol.FitsScreen(text)) return [text];

        var tokens = Tokenize(text);
        int totalChars = tokens.Sum(t => t.Chars);
        int chunks = (int)Math.Ceiling(totalChars / (double)HaloProtocol.MaxTextChars);
        int target = (int)Math.Ceiling(totalChars / (double)chunks);

        var result = new List<string>();
        var current = new StringBuilder();
        int curChars = 0, curBytes = 0;

        void Flush()
        {
            var s = current.ToString().Trim();
            if (s.Length > 0) result.Add(s);
            current.Clear();
            curChars = curBytes = 0;
        }

        foreach (var tok in tokens)
        {
            string piece = tok.SpaceBefore && current.Length > 0 ? " " + tok.Text : tok.Text;
            int pChars = piece.EnumerateRunes().Count();
            int pBytes = Encoding.UTF8.GetByteCount(piece);

            // 超长单词：硬切
            if (tok.Chars > HaloProtocol.MaxTextChars || tok.Bytes > HaloProtocol.MaxTextBytes)
            {
                Flush();
                foreach (var hard in HardSplit(tok.Text)) result.Add(hard);
                continue;
            }

            bool overflow = curChars + pChars > HaloProtocol.MaxTextChars || curBytes + pBytes > HaloProtocol.MaxTextBytes;
            bool reachedTarget = curChars >= target;
            if (current.Length > 0 && (overflow || reachedTarget))
            {
                Flush();
                piece = tok.Text;
                pChars = tok.Chars;
                pBytes = tok.Bytes;
            }
            current.Append(piece);
            curChars += pChars;
            curBytes += pBytes;
        }
        Flush();
        return result;
    }

    /// <summary>把歌词行展开为显示段：长行按字数比例分配该行时长；空行显示占位符。</summary>
    public static List<LyricSegment> BuildSegments(IReadOnlyList<LyricLine> lines)
    {
        var segs = new List<LyricSegment>(lines.Count);
        for (int i = 0; i < lines.Count; i++)
        {
            var line = lines[i];
            var parts = Split(line.Text);
            if (parts.Count == 0) { segs.Add(new LyricSegment(line.StartMs, BlankPlaceholder)); continue; }
            if (parts.Count == 1) { segs.Add(new LyricSegment(line.StartMs, parts[0])); continue; }

            int duration = i + 1 < lines.Count
                ? Math.Max(lines[i + 1].StartMs - line.StartMs, 0)
                : LastLineChunkMs * parts.Count;
            int total = parts.Sum(p => p.Length);
            double t = line.StartMs;
            foreach (var p in parts)
            {
                segs.Add(new LyricSegment((int)t, p));
                t += duration * (p.Length / (double)total);
            }
        }
        return segs;
    }

    /// <summary>查找 position 处应显示的段索引（-1 表示第一句之前），以及距离下一段的毫秒数（无下一段为 null）。</summary>
    public static (int Index, int? MsUntilNext) Locate(IReadOnlyList<LyricSegment> segs, int positionMs)
    {
        int lo = 0, hi = segs.Count - 1, idx = -1;
        while (lo <= hi)
        {
            int mid = (lo + hi) >>> 1;
            if (segs[mid].StartMs <= positionMs) { idx = mid; lo = mid + 1; }
            else hi = mid - 1;
        }
        int? next = idx + 1 < segs.Count ? segs[idx + 1].StartMs - positionMs : null;
        return (idx, next);
    }

    private readonly record struct Token(string Text, int Chars, int Bytes, bool SpaceBefore);

    /// <summary>分词：拉丁字母/数字连成单词；CJK 等其它字符每个字一个 token；标点黏附在前一个 token 上。</summary>
    private static List<Token> Tokenize(string text)
    {
        var tokens = new List<Token>();
        var word = new StringBuilder();
        bool spaceBefore = false, pendingSpace = false;

        void EndWord()
        {
            if (word.Length == 0) return;
            var s = word.ToString();
            tokens.Add(new Token(s, s.EnumerateRunes().Count(), Encoding.UTF8.GetByteCount(s), spaceBefore));
            word.Clear();
        }

        foreach (var r in text.EnumerateRunes())
        {
            if (Rune.IsWhiteSpace(r)) { EndWord(); pendingSpace = true; continue; }
            var cat = Rune.GetUnicodeCategory(r);
            bool isPunct = cat is UnicodeCategory.OtherPunctuation or UnicodeCategory.ClosePunctuation
                or UnicodeCategory.FinalQuotePunctuation or UnicodeCategory.DashPunctuation;
            bool isLatinish = r.Value < 0x2E80 && Rune.IsLetterOrDigit(r) || r.Value == '\'';

            if (isPunct && !pendingSpace && (word.Length > 0 || tokens.Count > 0))
            {
                if (word.Length > 0) { word.Append(r.ToString()); continue; }
                var last = tokens[^1];
                var s = last.Text + r;
                tokens[^1] = last with { Text = s, Chars = last.Chars + 1, Bytes = last.Bytes + r.Utf8SequenceLength };
                continue;
            }
            if (isLatinish)
            {
                if (word.Length == 0) { spaceBefore = pendingSpace; pendingSpace = false; }
                word.Append(r.ToString());
                continue;
            }
            EndWord();
            tokens.Add(new Token(r.ToString(), 1, r.Utf8SequenceLength, pendingSpace));
            pendingSpace = false;
        }
        EndWord();
        return tokens;
    }

    private static IEnumerable<string> HardSplit(string s)
    {
        var sb = new StringBuilder();
        int chars = 0, bytes = 0;
        foreach (var r in s.EnumerateRunes())
        {
            if (chars + 1 > HaloProtocol.MaxTextChars || bytes + r.Utf8SequenceLength > HaloProtocol.MaxTextBytes)
            {
                yield return sb.ToString();
                sb.Clear(); chars = bytes = 0;
            }
            sb.Append(r.ToString()); chars++; bytes += r.Utf8SequenceLength;
        }
        if (sb.Length > 0) yield return sb.ToString();
    }
}
