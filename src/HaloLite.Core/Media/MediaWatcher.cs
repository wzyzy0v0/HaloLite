using System.Diagnostics;
using HaloLite.Core.Protocol;
using Windows.Media.Control;

namespace HaloLite.Core.Media;

public sealed record TrackInfo(string AppId, string Title, string Artist, string Album, TimeSpan Duration)
{
    /// <summary>判断是否同一首歌（不比较时长，时长可能稍后才由时间线补上）。</summary>
    public bool SameSong(TrackInfo? other) =>
        other is not null && AppId == other.AppId && Title == other.Title && Artist == other.Artist;

    public override string ToString() => string.IsNullOrEmpty(Artist) ? Title : $"{Title} - {Artist}";
}

/// <summary>
/// 监听系统媒体传输控件（SMTC）。完全事件驱动；播放进度用"锚点 + 单调时钟"本地推算，不轮询。
/// 事件在线程池线程上触发。
/// </summary>
public sealed class MediaWatcher : IDisposable
{
    private GlobalSystemMediaTransportControlsSessionManager _manager = null!;
    private GlobalSystemMediaTransportControlsSession? _session;
    private readonly Lock _lock = new();

    private TimeSpan _anchorPosition;
    private long _anchorTimestamp = Stopwatch.GetTimestamp();
    private double _rate = 1.0;
    private string? _preferredAppId;

    public TrackInfo? Track { get; private set; }
    public bool IsPlaying { get; private set; }
    public Rgb? AlbumColor { get; private set; }

    /// <summary>只跟随指定播放器（AppUserModelId 子串匹配，如 "cloudmusic"），null 表示跟随系统当前会话。</summary>
    public string? PreferredAppId
    {
        get => _preferredAppId;
        set { _preferredAppId = value; SelectSession(); }
    }

    public event EventHandler? TrackChanged;
    public event EventHandler? PlaybackChanged;
    public event EventHandler? AlbumColorChanged;

    private MediaWatcher() { }

    public static async Task<MediaWatcher> CreateAsync(string? preferredAppId = null)
    {
        var w = new MediaWatcher { _preferredAppId = preferredAppId };
        w._manager = await GlobalSystemMediaTransportControlsSessionManager.RequestAsync();
        w._manager.CurrentSessionChanged += (_, _) => w.SelectSession();
        w._manager.SessionsChanged += (_, _) => w.SelectSession();
        w.SelectSession();
        return w;
    }

    /// <summary>当前播放位置估算值。</summary>
    public TimeSpan Position
    {
        get
        {
            lock (_lock)
            {
                if (!IsPlaying) return _anchorPosition;
                var elapsed = Stopwatch.GetElapsedTime(_anchorTimestamp);
                return _anchorPosition + elapsed * _rate;
            }
        }
    }

    public IReadOnlyList<string> GetSessionAppIds() =>
        _manager.GetSessions().Select(s => s.SourceAppUserModelId).ToList();

    private void SelectSession()
    {
        GlobalSystemMediaTransportControlsSession? target;
        try
        {
            target = _preferredAppId is { Length: > 0 } pref
                ? _manager.GetSessions().FirstOrDefault(s => s.SourceAppUserModelId.Contains(pref, StringComparison.OrdinalIgnoreCase))
                : _manager.GetCurrentSession();
        }
        catch { target = null; }

        lock (_lock)
        {
            if (_session?.SourceAppUserModelId == target?.SourceAppUserModelId && _session is not null) return;
            if (_session is not null)
            {
                _session.MediaPropertiesChanged -= OnMediaPropertiesChanged;
                _session.PlaybackInfoChanged -= OnPlaybackInfoChanged;
                _session.TimelinePropertiesChanged -= OnTimelineChanged;
            }
            _session = target;
            if (_session is not null)
            {
                _session.MediaPropertiesChanged += OnMediaPropertiesChanged;
                _session.PlaybackInfoChanged += OnPlaybackInfoChanged;
                _session.TimelinePropertiesChanged += OnTimelineChanged;
            }
        }

        if (target is null)
        {
            SetPlaying(false);
            AlbumColor = null;
            SetTrack(null);
            return;
        }
        RefreshTimeline();
        RefreshPlayback();
        _ = RefreshMediaAsync();
    }

    private void OnMediaPropertiesChanged(GlobalSystemMediaTransportControlsSession s, MediaPropertiesChangedEventArgs e) => _ = RefreshMediaAsync();
    private void OnPlaybackInfoChanged(GlobalSystemMediaTransportControlsSession s, PlaybackInfoChangedEventArgs e) => RefreshPlayback();
    private void OnTimelineChanged(GlobalSystemMediaTransportControlsSession s, TimelinePropertiesChangedEventArgs e) => RefreshTimeline();

    private async Task RefreshMediaAsync()
    {
        var s = _session;
        if (s is null) return;
        try
        {
            var p = await s.TryGetMediaPropertiesAsync();
            if (p is null || string.IsNullOrWhiteSpace(p.Title)) { SetTrack(null); return; }
            var duration = TimeSpan.Zero;
            try { var tl = s.GetTimelineProperties(); duration = tl.EndTime - tl.StartTime; } catch { }
            var newTrack = new TrackInfo(s.SourceAppUserModelId, p.Title.Trim(), (p.Artist ?? "").Trim(), (p.AlbumTitle ?? "").Trim(), duration);
            bool songChanged = !newTrack.SameSong(Track);
            SetTrack(newTrack);

            if (songChanged || AlbumColor is null)
            {
                var color = await AlbumColorExtractor.ExtractAsync(p.Thumbnail);
                if (color != AlbumColor)
                {
                    AlbumColor = color;
                    AlbumColorChanged?.Invoke(this, EventArgs.Empty);
                }
            }
        }
        catch { /* 会话已失效，等待下一次 SessionsChanged */ }
    }

    private void RefreshPlayback()
    {
        var s = _session;
        if (s is null) return;
        try
        {
            var info = s.GetPlaybackInfo();
            lock (_lock) _rate = info.PlaybackRate is > 0 ? info.PlaybackRate.Value : 1.0;
            SetPlaying(info.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing);
        }
        catch { }
    }

    private void RefreshTimeline()
    {
        var s = _session;
        if (s is null) return;
        try
        {
            var tl = s.GetTimelineProperties();
            var pos = tl.Position;
            var duration = tl.EndTime - tl.StartTime;
            lock (_lock)
            {
                // 时间线是"在 LastUpdatedTime 时刻的位置"，播放中需加上流逝时间
                if (IsPlaying)
                {
                    var elapsed = DateTimeOffset.Now - tl.LastUpdatedTime;
                    if (elapsed > TimeSpan.Zero && (duration <= TimeSpan.Zero || pos + elapsed <= duration))
                        pos += elapsed * _rate;
                }
                _anchorPosition = pos;
                _anchorTimestamp = Stopwatch.GetTimestamp();
                if (Track is { } t && duration > TimeSpan.Zero && t.Duration != duration)
                    Track = t with { Duration = duration };
            }
            PlaybackChanged?.Invoke(this, EventArgs.Empty);
        }
        catch { }
    }

    private void SetPlaying(bool playing)
    {
        lock (_lock)
        {
            if (IsPlaying == playing) return;
            // 状态切换时重新打锚点，保证暂停冻结、恢复续走
            var current = Position;
            IsPlaying = playing;
            _anchorPosition = current;
            _anchorTimestamp = Stopwatch.GetTimestamp();
        }
        PlaybackChanged?.Invoke(this, EventArgs.Empty);
    }

    private void SetTrack(TrackInfo? track)
    {
        bool changed;
        lock (_lock)
        {
            changed = !(track?.SameSong(Track) ?? Track is null);
            if (!changed && track is not null && Track is not null && track.Duration > TimeSpan.Zero)
                Track = Track with { Duration = track.Duration, Album = track.Album };
            if (changed) Track = track;
        }
        if (changed) TrackChanged?.Invoke(this, EventArgs.Empty);
    }

    public void Dispose()
    {
        lock (_lock)
        {
            if (_session is not null)
            {
                _session.MediaPropertiesChanged -= OnMediaPropertiesChanged;
                _session.PlaybackInfoChanged -= OnPlaybackInfoChanged;
                _session.TimelinePropertiesChanged -= OnTimelineChanged;
                _session = null;
            }
        }
    }
}
