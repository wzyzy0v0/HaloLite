using System.Threading.Channels;
using HaloLite.Core.Hid;
using HaloLite.Core.Lyrics;
using HaloLite.Core.Media;
using HaloLite.Core.Protocol;

namespace HaloLite.Core;

public sealed class EngineOptions
{
    public TextLayout LyricLayout { get; set; } = TextLayout.Center;
    public Rgb TextColor { get; set; } = new(0x66, 0xAF, 0xFF);
    /// <summary>歌词整体偏移，正数 = 歌词提前显示。</summary>
    public int OffsetMs { get; set; } = 0;
    /// <summary>暂停/停止后多久切回时钟场景；null 表示不切回。</summary>
    public TimeSpan? RestoreSceneDelay { get; set; } = TimeSpan.FromSeconds(5);
    public Scene RestoreScene { get; set; } = Scene.Clock;
    /// <summary>无歌词时滚动显示 "歌名 - 歌手"。</summary>
    public bool ShowTitleWhenNoLyrics { get; set; } = true;
    /// <summary>切歌时自动从专辑封面提取主色同步到氛围灯。</summary>
    public bool SyncAmbientWithAlbumColor { get; set; } = true;
    /// <summary>封面联动时的氛围灯灯效（支持单色 RGB 的 Breathing / Static）。</summary>
    public AmbientEffect AlbumAmbientEffect { get; set; } = AmbientEffect.Breathing;
    public AmbientBrightness AlbumAmbientBrightness { get; set; } = AmbientBrightness.Medium;
    public int AlbumAmbientSpeed { get; set; } = 5;
    /// <summary>切歌时自动用专辑封面主色作为像素屏文字颜色。</summary>
    public bool SyncScreenWithAlbumColor { get; set; } = false;
    public AmbientEffect AmbientEffect { get; set; } = AmbientEffect.Breathing;
    public AmbientBrightness AmbientBrightness { get; set; } = AmbientBrightness.Medium;
    public int AmbientSpeed { get; set; } = 5;
    public bool AmbientEnabled { get; set; } = true;
    public string? PreferredAppId { get; set; }
    public string CacheDirectory { get; set; } =
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "HaloLite", "lyrics");
}

public enum EngineStatus { NoDevice, Idle, Searching, Lyrics, NoLyrics, Paused }

/// <summary>
/// 核心引擎：SMTC 事件 → 歌词 → 屏幕。所有状态变更在单一串行队列中执行（无锁、无轮询）。
/// </summary>
public sealed class LyricsEngine : IAsyncDisposable
{
    private readonly EngineOptions _opt;
    private readonly LyricsService _lyrics;
    private readonly Channel<Func<Task>> _queue = Channel.CreateUnbounded<Func<Task>>(new() { SingleReader = true });
    private readonly Timer _tickTimer;
    private readonly Timer _idleTimer;
    private readonly Timer _debounceTimer;
    private MediaWatcher? _media;
    private Task? _loop;

    private HaloDevice? _device;
    private DateTime _lastOpenAttempt = DateTime.MinValue;
    private bool _textMode;
    private TextLayout _currentLayout;
    private Rgb? _lastScreenColor;
    private string? _lastText;

    private TrackInfo? _track;
    private List<LyricSegment>? _segments;
    private int _index = -1;
    private CancellationTokenSource? _fetchCts;
    private bool _paused = true;
    private bool _pushEnabled = true;
    private Rgb? _lastAppliedAlbumAmbient;

    public EngineStatus Status { get; private set; } = EngineStatus.Idle;
    public bool LyricsPushEnabled => _pushEnabled;
    public Rgb? CurrentAlbumColor => _media?.AlbumColor;
    public Rgb EffectiveTextColor => _opt.SyncScreenWithAlbumColor && _media?.AlbumColor is { } ac ? ac : _opt.TextColor;
    public TrackInfo? CurrentTrack => _track;
    public string? CurrentText => _lastText;
    public string? LyricsSource { get; private set; }
    public HaloDevice? Device => _device;
    public LyricsService LyricsService => _lyrics;
    public EngineOptions Options => _opt;

    public event Action<string>? Log;
    /// <summary>状态/当前歌词变化（在线程池线程触发，UI 需自行切回 UI 线程）。</summary>
    public event EventHandler? StateChanged;

    public LyricsEngine(EngineOptions options)
    {
        _opt = options;
        _lyrics = new LyricsService(options.CacheDirectory);
        _lyrics.Log += m => Log?.Invoke(m);
        _tickTimer = new Timer(_ => Post(TickAsync));
        _idleTimer = new Timer(_ => Post(RestoreSceneAsync));
        _debounceTimer = new Timer(_ => Post(BeginFetchAsync));
    }

    public async Task StartAsync()
    {
        _loop = Task.Run(RunLoopAsync);
        _media = await MediaWatcher.CreateAsync(_opt.PreferredAppId).ConfigureAwait(false);
        _media.TrackChanged += (_, _) => Post(OnTrackChangedAsync);
        _media.PlaybackChanged += (_, _) => Post(OnPlaybackChangedAsync);
        _media.AlbumColorChanged += (_, _) => Post(OnAlbumColorChangedAsync);
        Post(OnTrackChangedAsync);
    }

    public IReadOnlyList<string> GetMediaSessions() => _media?.GetSessionAppIds() ?? [];

    public void SetPreferredApp(string? appId)
    {
        _opt.PreferredAppId = appId;
        if (_media is not null) _media.PreferredAppId = appId;
    }

    /// <summary>在引擎队列中执行一个设备操作（用于 UI 调音量/灯光等，避免与歌词写入冲突）。</summary>
    public Task<T?> RunOnDeviceAsync<T>(Func<HaloDevice, Task<T>> action)
    {
        var tcs = new TaskCompletionSource<T?>(TaskCreationOptions.RunContinuationsAsynchronously);
        Post(async () =>
        {
            var d = EnsureDevice(force: true);
            if (d is null) { tcs.TrySetResult(default); return; }
            try { tcs.TrySetResult(await action(d)); }
            catch (Exception ex) { tcs.TrySetException(ex); }
        });
        return tcs.Task;
    }

    /// <summary>外部切换了屏幕场景/文字后调用，让下一句歌词重新发送布局。</summary>
    public void InvalidateScreen() => Post(() => { _textMode = false; _lastText = null; return Task.CompletedTask; });

    /// <summary>重新搜索当前歌曲歌词（清除缓存）。</summary>
    public void RefetchLyrics() => Post(() =>
    {
        if (_track is not null) _lyrics.Invalidate(_track);
        return BeginFetchAsync();
    });

    public void SetOffset(int ms) => Post(() => { _opt.OffsetMs = ms; return TickAsync(); });

    /// <summary>暂停或恢复向音响屏幕推送歌词（不影响音乐播放）。</summary>
    public void SetLyricsPushEnabled(bool enabled) => Post(() =>
    {
        if (_pushEnabled == enabled) return Task.CompletedTask;
        _pushEnabled = enabled;
        if (!enabled)
        {
            _tickTimer.Change(Timeout.Infinite, Timeout.Infinite);
            Log?.Invoke("已暂停歌词推送");
            StateChanged?.Invoke(this, EventArgs.Empty);
            return Task.CompletedTask;
        }
        Log?.Invoke("已恢复歌词推送");
        _textMode = false;
        _index = int.MinValue;
        StateChanged?.Invoke(this, EventArgs.Empty);
        return OnPlaybackChangedAsync();
    });

    /// <summary>在引擎队列内安全更新运行参数并按需立即刷新屏幕与封面联动。</summary>
    public void UpdateOptions(Action<EngineOptions> update, bool refreshScreen = true) => Post(async () =>
    {
        update(_opt);
        _lastAppliedAlbumAmbient = null;
        if (_opt.SyncAmbientWithAlbumColor && _opt.AmbientEnabled && _media?.AlbumColor is not null)
            await ApplyAlbumAmbientAsync(_media.AlbumColor.Value).ConfigureAwait(false);

        if (!refreshScreen) return;
        _textMode = false;
        _lastScreenColor = null;
        _index = int.MinValue;
        if (!_paused && _pushEnabled)
            await TickAsync().ConfigureAwait(false);
    });

    /// <summary>设备插拔通知（由 UI 层 WM_DEVICECHANGE 转发）。</summary>
    public void NotifyDeviceChanged() => Post(() =>
    {
        if (_device is { IsConnected: true }) return Task.CompletedTask;
        _lastOpenAttempt = DateTime.MinValue;
        if (EnsureDevice() is not null && !_paused) return TickAsync();
        return Task.CompletedTask;
    });

    // ---------------- 内部 ----------------

    private void Post(Func<Task> work) => _queue.Writer.TryWrite(work);

    private async Task RunLoopAsync()
    {
        await foreach (var work in _queue.Reader.ReadAllAsync().ConfigureAwait(false))
        {
            try { await work().ConfigureAwait(false); }
            catch (Exception ex) { Log?.Invoke($"引擎错误: {ex.Message}"); }
        }
    }

    private Task OnTrackChangedAsync()
    {
        var track = _media?.Track;
        if (track?.SameSong(_track) == true) return OnPlaybackChangedAsync();

        _fetchCts?.Cancel();
        _track = track;
        _segments = null;
        _index = -1;
        LyricsSource = null;
        _tickTimer.Change(Timeout.Infinite, Timeout.Infinite);

        if (track is null)
        {
            SetStatus(EngineStatus.Idle);
            return OnPlaybackChangedAsync();
        }

        Log?.Invoke($"切歌: {track}  [{track.AppId}]");
        SetStatus(EngineStatus.Searching);
        // 去抖：快速切歌时只搜索最后一首；也等时长信息到位
        _debounceTimer.Change(400, Timeout.Infinite);
        return OnPlaybackChangedAsync();
    }

    private Task BeginFetchAsync()
    {
        var track = _media?.Track ?? _track;
        if (track is null || !track.SameSong(_track)) return Task.CompletedTask;
        _track = track;

        _fetchCts?.Cancel();
        var cts = _fetchCts = new CancellationTokenSource();
        _ = Task.Run(async () =>
        {
            LyricsResult? result = null;
            try { result = await _lyrics.GetAsync(track, cts.Token).ConfigureAwait(false); }
            catch (OperationCanceledException) { return; }
            catch (Exception ex) { Log?.Invoke($"歌词获取异常: {ex.Message}"); }
            Post(() => ApplyLyricsAsync(track, result, cts));
        });
        return Task.CompletedTask;
    }

    private async Task ApplyLyricsAsync(TrackInfo track, LyricsResult? result, CancellationTokenSource cts)
    {
        if (cts.IsCancellationRequested || !track.SameSong(_track)) return;

        if (result is null || result.Lines.Count == 0)
        {
            Log?.Invoke("未找到歌词");
            _segments = null;
            LyricsSource = null;
            SetStatus(EngineStatus.NoLyrics);
            if (!_paused) await ShowTitleAsync().ConfigureAwait(false);
            return;
        }

        _segments = LyricSplitter.BuildSegments(result.Lines);
        _index = int.MinValue; // 强制下一次 Tick 刷新
        LyricsSource = result.Source;
        Log?.Invoke($"歌词来源: {result.Source}，{result.Lines.Count} 行 → {_segments.Count} 段");
        SetStatus(_paused ? EngineStatus.Paused : EngineStatus.Lyrics);
        await TickAsync().ConfigureAwait(false);
    }

    private async Task OnPlaybackChangedAsync()
    {
        bool playing = _media?.IsPlaying == true && _track is not null;
        bool wasPaused = _paused;
        _paused = !playing;

        if (!playing)
        {
            _tickTimer.Change(Timeout.Infinite, Timeout.Infinite);
            if (wasPaused != _paused)
            {
                SetStatus(_track is null ? EngineStatus.Idle : EngineStatus.Paused);
                if (_opt.RestoreSceneDelay is { } delay) _idleTimer.Change(delay, Timeout.InfiniteTimeSpan);
            }
            return;
        }

        _idleTimer.Change(Timeout.Infinite, Timeout.Infinite);
        if (_segments is not null)
        {
            if (Status != EngineStatus.Lyrics) SetStatus(EngineStatus.Lyrics);
            await TickAsync().ConfigureAwait(false);
        }
        else if (Status == EngineStatus.NoLyrics || wasPaused)
        {
            if (Status == EngineStatus.Paused) SetStatus(EngineStatus.Searching);
            await ShowTitleAsync().ConfigureAwait(false);
        }
    }

    private async Task TickAsync()
    {
        if (_paused || _segments is null || _media is null) return;

        int pos = (int)_media.Position.TotalMilliseconds + _opt.OffsetMs;
        var (idx, next) = LyricSplitter.Locate(_segments, pos);

        if (idx != _index)
        {
            _index = idx;
            if (idx >= 0) await DisplayAsync(_segments[idx].Text, _opt.LyricLayout).ConfigureAwait(false);
            else await ShowTitleAsync().ConfigureAwait(false);
        }

        // 一次性计时器：精确睡到下一段开始（+15ms 余量），期间零开销
        if (next is { } ms) _tickTimer.Change(Math.Max(ms + 15, 20), Timeout.Infinite);
        else _tickTimer.Change(Timeout.Infinite, Timeout.Infinite);
    }

    private Task ShowTitleAsync()
    {
        if (!_opt.ShowTitleWhenNoLyrics || _track is null) return Task.CompletedTask;
        var title = _track.ToString();
        var layout = HaloProtocol.FitsScreen(title) ? _opt.LyricLayout : TextLayout.ScrollRightToLeft;
        return DisplayAsync(title, layout);
    }

    private async Task OnAlbumColorChangedAsync()
    {
        var ac = _media?.AlbumColor;
        StateChanged?.Invoke(this, EventArgs.Empty);
        if (ac is null) return;

        if (_opt.SyncAmbientWithAlbumColor && _opt.AmbientEnabled && ac != _lastAppliedAlbumAmbient)
            await ApplyAlbumAmbientAsync(ac.Value).ConfigureAwait(false);

        if (_opt.SyncScreenWithAlbumColor && !_paused && _pushEnabled)
        {
            _textMode = false;
            _lastScreenColor = null;
            _index = int.MinValue;
            await TickAsync().ConfigureAwait(false);
        }
    }

    private async Task ApplyAlbumAmbientAsync(Rgb color)
    {
        var d = EnsureDevice();
        if (d is null) return;
        try
        {
            // 仅 Breathing / Static 支持指定单色 RGB
            var effect = _opt.AlbumAmbientEffect is AmbientEffect.Breathing or AmbientEffect.Static
                ? _opt.AlbumAmbientEffect
                : AmbientEffect.Breathing;
            await d.SetAmbientAsync(effect, color, _opt.AlbumAmbientBrightness, Math.Clamp(_opt.AlbumAmbientSpeed, 1, 10)).ConfigureAwait(false);
            _lastAppliedAlbumAmbient = color;
            Log?.Invoke($"氛围灯已同步封面色: {color} ({effect})");
        }
        catch (Exception ex) { Log?.Invoke($"同步封面氛围灯失败: {ex.Message}"); }
    }

    private async Task RestoreSceneAsync()
    {
        if (!_paused || !_textMode) return;
        var d = EnsureDevice();
        if (d is null) return;
        try
        {
            await d.SetSceneAsync(_opt.RestoreScene, EffectiveTextColor).ConfigureAwait(false);
            _textMode = false;
            _lastText = null;
            _index = int.MinValue;
            Log?.Invoke($"已切回场景: {_opt.RestoreScene}");
            StateChanged?.Invoke(this, EventArgs.Empty);
        }
        catch (Exception ex) { Log?.Invoke($"切换场景失败: {ex.Message}"); }
    }

    private async Task DisplayAsync(string text, TextLayout layout)
    {
        if (!_pushEnabled) return;
        if (string.IsNullOrWhiteSpace(text)) text = LyricSplitter.BlankPlaceholder;
        if (_textMode && layout == _currentLayout && text == _lastText) return;

        var d = EnsureDevice();
        if (d is null) return;
        try
        {
            var color = EffectiveTextColor;
            // 像素屏文字颜色由 0xEF 03 (ScreenColor) 单独控制；颜色变化或首次进文字模式时同步下发
            if (_lastScreenColor != color)
            {
                await d.SendAsync(HaloProtocol.ScreenColor(color), HaloProtocol.TextLayout(layout, color), HaloProtocol.Text(text)).ConfigureAwait(false);
                _lastScreenColor = color;
            }
            else
            {
                await d.SendAsync(HaloProtocol.TextLayout(layout, color), HaloProtocol.Text(text)).ConfigureAwait(false);
            }

            _textMode = true;
            _currentLayout = layout;
            _lastText = text;
            StateChanged?.Invoke(this, EventArgs.Empty);
        }
        catch (Exception ex)
        {
            Log?.Invoke($"写入设备失败: {ex.Message}");
            _textMode = false;
        }
    }

    private HaloDevice? EnsureDevice(bool force = false)
    {
        if (_device is { IsConnected: true }) return _device;
        if (!force && DateTime.UtcNow - _lastOpenAttempt < TimeSpan.FromSeconds(5)) return null;
        _lastOpenAttempt = DateTime.UtcNow;

        _device?.Dispose();
        _device = HaloDevice.TryOpen();
        _textMode = false;
        _lastText = null;
        if (_device is null)
        {
            if (Status != EngineStatus.NoDevice) Log?.Invoke("未找到 Halo 设备");
            SetStatus(EngineStatus.NoDevice);
            return null;
        }
        _device.Disconnected += (_, _) => Post(() =>
        {
            Log?.Invoke("设备已断开");
            SetStatus(EngineStatus.NoDevice);
            return Task.CompletedTask;
        });
        Log?.Invoke($"已连接设备: {_device.Product}");
        if (Status == EngineStatus.NoDevice) SetStatus(_paused ? EngineStatus.Paused : EngineStatus.Lyrics);
        return _device;
    }

    private void SetStatus(EngineStatus s)
    {
        if (Status == s) return;
        Status = s;
        StateChanged?.Invoke(this, EventArgs.Empty);
    }

    public async ValueTask DisposeAsync()
    {
        _fetchCts?.Cancel();
        _queue.Writer.TryComplete();
        await _tickTimer.DisposeAsync();
        await _idleTimer.DisposeAsync();
        await _debounceTimer.DisposeAsync();
        if (_loop is not null) await _loop.ConfigureAwait(false);
        _media?.Dispose();
        _device?.Dispose();
    }
}
