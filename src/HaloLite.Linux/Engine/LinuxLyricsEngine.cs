using System.Threading.Channels;
using HaloLite.Core.Lyrics;
using HaloLite.Core.Media;
using HaloLite.Core.Protocol;
using HaloLite.Linux.Hid;
using HaloLite.Linux.Media;

namespace HaloLite.Linux.Engine;

/// <summary>Linux 版引擎参数，字段与 Windows 版 EngineOptions 一一对应。</summary>
public sealed class LinuxEngineOptions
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
    /// <summary>封面联动时的氛围灯灯效（仅 Breathing / Static 支持单色 RGB，与 Windows 版 v1.0.3 一致）。</summary>
    public AmbientEffect AlbumAmbientEffect { get; set; } = AmbientEffect.Breathing;
    public AmbientBrightness AlbumAmbientBrightness { get; set; } = AmbientBrightness.Medium;
    public int AlbumAmbientSpeed { get; set; } = 5;
    /// <summary>切歌时自动用专辑封面主色作为像素屏文字颜色。</summary>
    public bool SyncScreenWithAlbumColor { get; set; } = false;
    public AmbientEffect AmbientEffect { get; set; } = AmbientEffect.Breathing;
    public AmbientBrightness AmbientBrightness { get; set; } = AmbientBrightness.Medium;
    public int AmbientSpeed { get; set; } = 5;
    public bool AmbientEnabled { get; set; } = true;
    /// <summary>只跟随指定播放器（MPRIS 总线名子串，如 "spotify"）。</summary>
    public string? PreferredAppId { get; set; }
    public string CacheDirectory { get; set; } = DefaultCacheDirectory();

    public static string DefaultCacheDirectory()
    {
        var xdg = Environment.GetEnvironmentVariable("XDG_CACHE_HOME");
        var baseDir = !string.IsNullOrEmpty(xdg) ? xdg : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".cache");
        return Path.Combine(baseDir, "halolite", "lyrics");
    }
}

public enum LinuxEngineStatus { NoDevice, Idle, Searching, Lyrics, NoLyrics, Paused }

/// <summary>
/// Linux 版核心引擎：MPRIS 事件 → 歌词 → hidraw 屏幕。
/// 结构与 Windows 版 LyricsEngine 对齐：单一串行队列、事件驱动、精确定时唤醒、零轮询。
/// 设备热插拔：Linux 无 WM_DEVICECHANGE 等价的现成事件，这里用"打开失败后惰性重试"
/// （Tick/Display 时 EnsureDevice 带 5 秒节流），插上后自动恢复，等效于热插拔重连。
/// </summary>
public sealed class LinuxLyricsEngine : IAsyncDisposable
{
    private readonly LinuxEngineOptions _opt;
    private readonly LyricsService _lyrics;
    private readonly Channel<Func<Task>> _queue = Channel.CreateUnbounded<Func<Task>>(new() { SingleReader = true });
    private readonly Timer _tickTimer;
    private readonly Timer _idleTimer;
    private readonly Timer _debounceTimer;
    private MprisWatcher? _media;
    private Task? _loop;

    private HidrawDevice? _device;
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

    /// <summary>歌词推送总开关（GUI 用，实时生效）。</summary>
    public bool PushEnabled
    {
        get => _pushEnabled;
        set
        {
            _pushEnabled = value;
            if (!value) { _textMode = false; _lastText = null; }
            StateChanged?.Invoke(this, EventArgs.Empty);
        }
    }

    /// <summary>设置只跟随的播放器（MPRIS 总线名子串），实时生效。</summary>
    public void SetPreferredAppId(string? appId)
    {
        _opt.PreferredAppId = appId;
        if (_media is not null) _media.PreferredAppId = appId;
    }

    /// <summary>供 GUI 的手动控制（灯光/音量/文本）共用引擎的设备连接，避免双开句柄。</summary>
    public Task<HidrawDevice?> GetDeviceAsync()
    {
        var tcs = new TaskCompletionSource<HidrawDevice?>();
        Post(() =>
        {
            tcs.TrySetResult(EnsureDevice(force: true));
            return Task.CompletedTask;
        });
        return tcs.Task;
    }

    public LinuxEngineStatus Status { get; private set; } = LinuxEngineStatus.Idle;
    public Rgb? CurrentAlbumColor => _media?.AlbumColor;
    public Rgb EffectiveTextColor => _opt.SyncScreenWithAlbumColor && _media?.AlbumColor is { } ac ? ac : _opt.TextColor;
    public TrackInfo? CurrentTrack => _track;
    public string? CurrentText => _lastText;
    public string? LyricsSource { get; private set; }
    public HidrawDevice? Device => _device;

    public event Action<string>? Log;
    public event EventHandler? StateChanged;

    public LinuxLyricsEngine(LinuxEngineOptions options)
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
        _media = await MprisWatcher.CreateAsync(_opt.PreferredAppId).ConfigureAwait(false);
        _media.TrackChanged += (_, _) => Post(OnTrackChangedAsync);
        _media.PlaybackChanged += (_, _) => Post(OnPlaybackChangedAsync);
        _media.AlbumColorChanged += (_, _) => Post(OnAlbumColorChangedAsync);
        Post(OnTrackChangedAsync);
    }

    public IReadOnlyList<string> GetMediaSessions() => _media?.GetSessionAppIds() ?? [];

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
            SetStatus(LinuxEngineStatus.Idle);
            return OnPlaybackChangedAsync();
        }

        Log?.Invoke($"切歌: {track}  [{track.AppId}]");
        SetStatus(LinuxEngineStatus.Searching);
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
            SetStatus(LinuxEngineStatus.NoLyrics);
            if (!_paused) await ShowTitleAsync().ConfigureAwait(false);
            return;
        }

        _segments = LyricSplitter.BuildSegments(result.Lines);
        _index = int.MinValue;
        LyricsSource = result.Source;
        Log?.Invoke($"歌词来源: {result.Source}，{result.Lines.Count} 行 → {_segments.Count} 段");
        SetStatus(_paused ? LinuxEngineStatus.Paused : LinuxEngineStatus.Lyrics);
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
                SetStatus(_track is null ? LinuxEngineStatus.Idle : LinuxEngineStatus.Paused);
                if (_opt.RestoreSceneDelay is { } delay) _idleTimer.Change(delay, Timeout.InfiniteTimeSpan);
            }
            return;
        }

        _idleTimer.Change(Timeout.Infinite, Timeout.Infinite);
        if (_segments is not null)
        {
            if (Status != LinuxEngineStatus.Lyrics) SetStatus(LinuxEngineStatus.Lyrics);
            await TickAsync().ConfigureAwait(false);
        }
        else if (Status == LinuxEngineStatus.NoLyrics || wasPaused)
        {
            if (Status == LinuxEngineStatus.Paused) SetStatus(LinuxEngineStatus.Searching);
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
            // 仅 Breathing / Static 支持指定单色 RGB（与 Windows 版 v1.0.3 一致）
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
            // 与 Windows 版 v1.0.3 一致：文字颜色由 ScreenColor 单独控制，颜色变化或首次进入文字模式时才下发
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

    private HidrawDevice? EnsureDevice(bool force = false)
    {
        if (_device is { IsConnected: true }) return _device;
        if (!force && DateTime.UtcNow - _lastOpenAttempt < TimeSpan.FromSeconds(5)) return null;
        _lastOpenAttempt = DateTime.UtcNow;

        _device?.Dispose();
        try { _device = HidrawDevice.TryOpen(); }
        catch (UnauthorizedAccessException ex)
        {
            Log?.Invoke($"打开设备权限不足: {ex.Message}（请安装 packaging/99-halolite.rules 后重新插拔设备）");
            _device = null;
        }
        _textMode = false;
        _lastText = null;
        if (_device is null)
        {
            if (Status != LinuxEngineStatus.NoDevice) Log?.Invoke("未找到 Halo 设备");
            SetStatus(LinuxEngineStatus.NoDevice);
            return null;
        }
        _device.Disconnected += (_, _) => Post(() =>
        {
            Log?.Invoke("设备已断开");
            SetStatus(LinuxEngineStatus.NoDevice);
            return Task.CompletedTask;
        });
        Log?.Invoke($"已连接设备: {_device.Product}");
        if (Status == LinuxEngineStatus.NoDevice) SetStatus(_paused ? LinuxEngineStatus.Paused : LinuxEngineStatus.Lyrics);
        return _device;
    }

    private void SetStatus(LinuxEngineStatus s)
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
