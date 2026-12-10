namespace HaloLite.Core.Media;

/// <summary>
/// 与 Core/Media/MediaWatcher.cs 中 TrackInfo 完全一致的定义。
/// LyricsService（共享源码）依赖它；Windows 版定义在 SMTC 的 MediaWatcher 文件里，
/// Linux 版单独提供，避免把 WinRT 依赖带进来。
/// </summary>
public sealed record TrackInfo(string AppId, string Title, string Artist, string Album, TimeSpan Duration)
{
    /// <summary>判断是否同一首歌（不比较时长，时长可能稍后才由时间线补上）。</summary>
    public bool SameSong(TrackInfo? other) =>
        other is not null && AppId == other.AppId && Title == other.Title && Artist == other.Artist;

    public override string ToString() => string.IsNullOrEmpty(Artist) ? Title : $"{Title} - {Artist}";
}
