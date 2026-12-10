using System.Security.Cryptography;
using System.Text;
using HaloLite.Core.Media;
using Lyricify.Lyrics.Helpers;
using Lyricify.Lyrics.Models;
using Lyricify.Lyrics.Searchers;
using Lyricify.Lyrics.Searchers.Helpers;

namespace HaloLite.Core.Lyrics;

public enum LyricSource { Netease, QQMusic, LRCLIB }

public sealed record LyricsResult(IReadOnlyList<LyricLine> Lines, string Source);

/// <summary>
/// 歌词获取：本地缓存 → 各在线源（Lyricify.Lyrics.Helper）。未找到的结果也会缓存，避免重复联网。
/// </summary>
public sealed class LyricsService(string cacheDirectory)
{
    private static readonly TimeSpan PerSourceTimeout = TimeSpan.FromSeconds(8);
    private static readonly TimeSpan NegativeCacheTtl = TimeSpan.FromHours(24);
    private static readonly char[] ArtistSeparators = ['/', '、', ',', '，', '&', ';'];

    public IReadOnlyList<LyricSource> Sources { get; set; } = [LyricSource.Netease, LyricSource.QQMusic, LyricSource.LRCLIB];
    public event Action<string>? Log;

    public async Task<LyricsResult?> GetAsync(TrackInfo track, CancellationToken ct)
    {
        Directory.CreateDirectory(cacheDirectory);
        var key = CacheKey(track);
        var lrcPath = Path.Combine(cacheDirectory, key + ".lrc");
        var nonePath = Path.Combine(cacheDirectory, key + ".none");

        if (File.Exists(lrcPath))
        {
            var cached = await File.ReadAllTextAsync(lrcPath, ct).ConfigureAwait(false);
            var lines = ParseLrc(cached);
            if (lines.Count > 0) return new LyricsResult(lines, ReadSourceTag(cached) + "(缓存)");
        }
        if (File.Exists(nonePath) && DateTime.UtcNow - File.GetLastWriteTimeUtc(nonePath) < NegativeCacheTtl)
            return null;

        var meta = new TrackMultiArtistMetadata
        {
            Title = track.Title,
            Artists = SplitArtists(track.Artist),
            AlbumArtists = SplitArtists(track.Artist),
            Album = track.Album,
            DurationMs = track.Duration > TimeSpan.Zero ? (int)track.Duration.TotalMilliseconds : null,
        };

        foreach (var source in Sources)
        {
            ct.ThrowIfCancellationRequested();
            string? lrc = null;
            try
            {
                lrc = await FetchAsync(source, meta, track).WaitAsync(PerSourceTimeout, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested) { throw; }
            catch (Exception ex) { Log?.Invoke($"[{source}] 失败: {ex.Message}"); }

            if (string.IsNullOrWhiteSpace(lrc)) continue;
            var lines = ParseLrc(lrc);
            if (lines.Count == 0) continue;

            await File.WriteAllTextAsync(lrcPath, $"[re:HaloLite:{source}]\n{lrc}", ct).ConfigureAwait(false);
            if (File.Exists(nonePath)) File.Delete(nonePath);
            return new LyricsResult(lines, source.ToString());
        }

        await File.WriteAllTextAsync(nonePath, track.ToString(), ct).ConfigureAwait(false);
        return null;
    }

    /// <summary>删除某首歌的缓存（含"未找到"标记），下次重新联网搜索。</summary>
    public void Invalidate(TrackInfo track)
    {
        var key = CacheKey(track);
        foreach (var ext in new[] { ".lrc", ".none" })
        {
            var p = Path.Combine(cacheDirectory, key + ext);
            if (File.Exists(p)) File.Delete(p);
        }
    }

    private static async Task<string?> FetchAsync(LyricSource source, TrackMultiArtistMetadata meta, TrackInfo track)
    {
        switch (source)
        {
            case LyricSource.Netease:
            {
                if (await SearchHelper.Search(meta, Searchers.Netease, CompareHelper.MatchType.Medium).ConfigureAwait(false) is not NeteaseSearchResult r)
                    return null;
                var lyric = await ProviderHelper.NeteaseApi.GetLyric(r.Id).ConfigureAwait(false);
                return lyric?.Lrc?.Lyric;
            }
            case LyricSource.QQMusic:
            {
                if (await SearchHelper.Search(meta, Searchers.QQMusic, CompareHelper.MatchType.Medium).ConfigureAwait(false) is not QQMusicSearchResult r)
                    return null;
                var lyric = await ProviderHelper.QQMusicApi.GetLyric(r.Mid).ConfigureAwait(false);
                var text = lyric?.Lyric;
                if (text is { Length: > 0 } && !text.TrimStart().StartsWith('['))
                {
                    try { text = Encoding.UTF8.GetString(Convert.FromBase64String(text)); } catch { }
                }
                return text;
            }
            case LyricSource.LRCLIB:
            {
                var r = await ProviderHelper.LRCLIBApi.Get(track.Title, track.Artist, track.Album,
                    track.Duration > TimeSpan.Zero ? track.Duration.TotalSeconds : 0).ConfigureAwait(false);
                return r?.SyncedLyrics;
            }
            default:
                return null;
        }
    }

    internal static List<LyricLine> ParseLrc(string lrc)
    {
        var data = ParseHelper.ParseLyrics(lrc, LyricsRawTypes.Lrc);
        if (data?.Lines is null) return [];
        return data.Lines
            .Where(l => l.StartTime.HasValue)
            .Select(l => new LyricLine(l.StartTime!.Value, (l.Text ?? "").Trim()))
            .OrderBy(l => l.StartMs)
            .ToList();
    }

    private static string ReadSourceTag(string cached)
    {
        const string prefix = "[re:HaloLite:";
        if (!cached.StartsWith(prefix)) return "缓存";
        int end = cached.IndexOf(']');
        return end > prefix.Length ? cached[prefix.Length..end] : "缓存";
    }

    private static List<string> SplitArtists(string artist) =>
        artist.Split(ArtistSeparators, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries).ToList() is { Count: > 0 } l
            ? l : [artist];

    private static string CacheKey(TrackInfo t)
    {
        var raw = $"{t.Title}|{t.Artist}".ToLowerInvariant();
        return Convert.ToHexString(SHA1.HashData(Encoding.UTF8.GetBytes(raw)))[..16];
    }
}
