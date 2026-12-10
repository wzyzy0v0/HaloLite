using System.Diagnostics;
using HaloLite.Core.Media;
using HaloLite.Core.Protocol;
using Tmds.DBus;

namespace HaloLite.Linux.Media;

// ---- D-Bus 代理接口（Tmds.DBus） ----

// 注意：Tmds.DBus 的代理接口不支持 C# event（其生成器要求接口成员都是以 Async 结尾的方法，
// event 的 add_ 访问器会直接抛 "does not end with 'Async'"）。信号一律用官方约定的
// Watch<信号名>Async(Action<参数元组>) 模式声明，返回的 IDisposable 即订阅句柄。
[DBusInterface("org.freedesktop.DBus")]
public interface IDBusDaemon : IDBusObject
{
    Task<string[]> ListNamesAsync();
    Task<IDisposable> WatchNameOwnerChangedAsync(Action<(string Name, string OldOwner, string NewOwner)> handler);
}

// Tmds.DBus 的属性约定（踩过两次坑）：名为 GetAsync/GetAllAsync/SetAsync 的方法被生成器当作
// 「属性访问器」，签名被写死——GetAsync 必须是 Task<object> GetAsync(string 属性名)、
// GetAllAsync 必须是 Task<IDictionary<string,object>> GetAllAsync()（无参），且只能声明在
// 属性所属的那个接口上（生成器用代理接口自身的 DBusInterface 名去调 Properties.Get/GetAll）。
// 原始 D-Bus 的 Get(s, s) 双参签名不被接受。所以：
// - 读属性的方法挂在 IMprisPlayer 上；
// - IDBusProperties 只保留 PropertiesChanged 信号的 Watch（该信号的接口就是 Properties 本身）。
[DBusInterface("org.freedesktop.DBus.Properties")]
public interface IDBusProperties : IDBusObject
{
    Task<IDisposable> WatchPropertiesChangedAsync(Action<(string Interface, IDictionary<string, object> Changed, string[] Invalidated)> handler);
}

[DBusInterface("org.mpris.MediaPlayer2.Player")]
public interface IMprisPlayer : IDBusObject
{
    Task<object> GetAsync(string propertyName);
    Task<IDictionary<string, object>> GetAllAsync();
    Task<IDisposable> WatchSeekedAsync(Action<long> handler);
}

/// <summary>
/// Linux 版媒体监听：MPRIS（D-Bus 会话总线 org.mpris.MediaPlayer2.*），对应 Windows 版的 SMTC MediaWatcher。
/// 完全事件驱动（PropertiesChanged / Seeked / NameOwnerChanged）；播放进度用"锚点 + 单调时钟"本地推算，不轮询。
/// 事件在 D-Bus 接收线程上触发，订阅方需自行切到自己的串行队列（引擎已处理）。
/// </summary>
public sealed class MprisWatcher : IDisposable
{
    private const string PlayerInterface = "org.mpris.MediaPlayer2.Player";
    private const string PlayerPath = "/org/mpris/MediaPlayer2";
    private static readonly HttpClient Http = new();

    private Connection _connection = null!;
    private IDBusDaemon _daemon = null!;
    private IDisposable? _nameOwnerSub;
    private readonly Lock _lock = new();
    private readonly Dictionary<string, PlayerState> _players = new();
    private string? _currentName;
    private string? _preferredAppId;

    private TimeSpan _anchorPosition;
    private long _anchorTimestamp = Stopwatch.GetTimestamp();
    private double _rate = 1.0;

    public TrackInfo? Track { get; private set; }
    public bool IsPlaying { get; private set; }
    public Rgb? AlbumColor { get; private set; }

    /// <summary>只跟随指定播放器（总线名子串匹配，如 "spotify"），null 表示跟随当前活跃播放器。</summary>
    public string? PreferredAppId
    {
        get => _preferredAppId;
        set { _preferredAppId = value; SelectPlayer(); }
    }

    public event EventHandler? TrackChanged;
    public event EventHandler? PlaybackChanged;
    public event EventHandler? AlbumColorChanged;

    private sealed class PlayerState
    {
        public required string Name;
        public required IDBusProperties Props;
        public required IMprisPlayer Player;
        public string Status = "Stopped";
        public IDictionary<string, object>? Metadata;
        public string? ArtUrl;
        public IDisposable? PropsSub;
        public IDisposable? SeekedSub;

        public void DisposeSubs()
        {
            try { PropsSub?.Dispose(); } catch { }
            try { SeekedSub?.Dispose(); } catch { }
            PropsSub = null;
            SeekedSub = null;
        }
    }

    private MprisWatcher() { }

    public static async Task<MprisWatcher> CreateAsync(string? preferredAppId = null)
    {
        var w = new MprisWatcher { _preferredAppId = preferredAppId };
        w._connection = new Connection(Address.Session);
        await w._connection.ConnectAsync().ConfigureAwait(false);
        w._daemon = w._connection.CreateProxy<IDBusDaemon>("org.freedesktop.DBus", "/org/freedesktop/DBus");
        w._nameOwnerSub = await w._daemon.WatchNameOwnerChangedAsync(w.OnNameOwnerChanged).ConfigureAwait(false);
        var names = await w._daemon.ListNamesAsync().ConfigureAwait(false);
        foreach (var name in names.Where(IsPlayerName))
            await w.AddPlayerAsync(name).ConfigureAwait(false);
        w.SelectPlayer();
        return w;
    }

    private static bool IsPlayerName(string name) => name.StartsWith("org.mpris.MediaPlayer2.", StringComparison.Ordinal);

    public IReadOnlyList<string> GetSessionAppIds()
    {
        lock (_lock) return _players.Keys.ToList();
    }

    /// <summary>当前播放位置估算值（锚点推算，与 Windows 版一致）。</summary>
    public TimeSpan Position
    {
        get
        {
            lock (_lock)
            {
                if (!IsPlaying) return _anchorPosition;
                return _anchorPosition + Stopwatch.GetElapsedTime(_anchorTimestamp) * _rate;
            }
        }
    }

    private void OnNameOwnerChanged((string Name, string OldOwner, string NewOwner) args)
    {
        if (!IsPlayerName(args.Name)) return;
        if (string.IsNullOrEmpty(args.OldOwner) && !string.IsNullOrEmpty(args.NewOwner))
            _ = AddPlayerAndSelectAsync(args.Name);
        else if (!string.IsNullOrEmpty(args.OldOwner) && string.IsNullOrEmpty(args.NewOwner))
        {
            PlayerState? removed = null;
            lock (_lock)
            {
                if (_players.TryGetValue(args.Name, out var st)) { removed = st; _players.Remove(args.Name); }
            }
            removed?.DisposeSubs();
            SelectPlayer();
        }
    }

    private async Task AddPlayerAndSelectAsync(string name)
    {
        await AddPlayerAsync(name).ConfigureAwait(false);
        SelectPlayer();
    }

    private async Task AddPlayerAsync(string name)
    {
        var props = _connection.CreateProxy<IDBusProperties>(name, PlayerPath);
        var player = _connection.CreateProxy<IMprisPlayer>(name, PlayerPath);
        var state = new PlayerState { Name = name, Props = props, Player = player };
        lock (_lock)
        {
            if (_players.ContainsKey(name)) return;
            _players[name] = state;
        }
        try
        {
            state.PropsSub = await props.WatchPropertiesChangedAsync(args => OnPlayerPropertiesChanged(state, args.Changed)).ConfigureAwait(false);
            state.SeekedSub = await player.WatchSeekedAsync(posUs =>
            {
                if (CurrentName() != name) return;
                Reanchor(TimeSpan.FromMicroseconds(posUs));
            }).ConfigureAwait(false);
        }
        catch { /* 订阅失败不阻塞：GetAll 首拉仍可工作，后续靠新播放器出现时的重订阅 */ }
        try
        {
            var all = await player.GetAllAsync().ConfigureAwait(false);
            ApplyAll(state, all);
        }
        catch { /* 播放器刚出现/消失，等待后续信号 */ }
    }

    private string? CurrentName() { lock (_lock) return _currentName; }

    private void ApplyAll(PlayerState state, IDictionary<string, object> all)
    {
        if (all.TryGetValue("PlaybackStatus", out var s) && s is string status) state.Status = status;
        if (all.TryGetValue("Metadata", out var m) && m is IDictionary<string, object> meta) state.Metadata = meta;
        if (all.TryGetValue("Rate", out var r) && r is double rate) { lock (_lock) _rate = rate; }
    }

    private void OnPlayerPropertiesChanged(PlayerState state, IDictionary<string, object> changed)
    {
        bool metadataChanged = false, statusChanged = false;
        if (changed.TryGetValue("Metadata", out var m) && m is IDictionary<string, object> meta)
        {
            state.Metadata = meta;
            metadataChanged = true;
        }
        if (changed.TryGetValue("PlaybackStatus", out var s) && s is string status)
        {
            state.Status = status;
            statusChanged = true;
        }
        if (changed.TryGetValue("Rate", out var r) && r is double rate)
        {
            lock (_lock) _rate = rate;
        }

        bool isCurrent = CurrentName() == state.Name;
        // 有播放器开始播放时抢占当前会话（对应 SMTC 的 CurrentSession 语义）
        if (statusChanged && state.Status == "Playing" && !isCurrent)
        {
            SelectPlayer();
            return;
        }
        if (!isCurrent) return;

        if (metadataChanged) RefreshTrack(state);
        if (statusChanged)
        {
            SetPlaying(state.Status == "Playing");
            _ = ReanchorFromPlayerAsync(state);
        }
        if (metadataChanged) _ = ReanchorFromPlayerAsync(state);
    }

    private void SelectPlayer()
    {
        PlayerState? target = null;
        lock (_lock)
        {
            if (_preferredAppId is { Length: > 0 } pref)
            {
                target = _players.Values.FirstOrDefault(p => p.Name.Contains(pref, StringComparison.OrdinalIgnoreCase));
            }
            target ??= _players.Values.FirstOrDefault(p => p.Status == "Playing")
                     ?? _players.Values.FirstOrDefault();
            _currentName = target?.Name;
        }

        if (target is null)
        {
            SetPlaying(false);
            AlbumColor = null;
            SetTrack(null);
            return;
        }
        RefreshTrack(target);
        SetPlaying(target.Status == "Playing");
        _ = ReanchorFromPlayerAsync(target);
    }

    private void RefreshTrack(PlayerState state)
    {
        var meta = state.Metadata;
        if (meta is null) { SetTrack(null); return; }

        string title = GetString(meta, "xesam:title");
        if (string.IsNullOrWhiteSpace(title)) { SetTrack(null); return; }
        string artist = meta.TryGetValue("xesam:artist", out var a)
            ? a switch
            {
                string[] arr => string.Join(", ", arr),
                string s => s,
                _ => "",
            }
            : "";
        string album = GetString(meta, "xesam:album");
        var duration = TimeSpan.Zero;
        if (meta.TryGetValue("mpris:length", out var len))
        {
            duration = len switch
            {
                long l => TimeSpan.FromMicroseconds(l),
                ulong ul => TimeSpan.FromMicroseconds((long)ul),
                _ => TimeSpan.Zero,
            };
        }

        var newTrack = new TrackInfo(state.Name, title.Trim(), artist.Trim(), album.Trim(), duration);
        bool songChanged = !newTrack.SameSong(Track);
        SetTrack(newTrack);

        string? artUrl = GetStringOrNull(meta, "mpris:artUrl");
        if ((songChanged || AlbumColor is null) && artUrl != state.ArtUrl)
        {
            state.ArtUrl = artUrl;
            _ = FetchAlbumColorAsync(newTrack, artUrl);
        }
    }

    private async Task FetchAlbumColorAsync(TrackInfo forTrack, string? artUrl)
    {
        Rgb? color = null;
        try
        {
            byte[]? bytes = null;
            if (!string.IsNullOrEmpty(artUrl))
            {
                if (artUrl.StartsWith("file://", StringComparison.OrdinalIgnoreCase))
                    bytes = await File.ReadAllBytesAsync(new Uri(artUrl).LocalPath).ConfigureAwait(false);
                else if (artUrl.StartsWith("http", StringComparison.OrdinalIgnoreCase))
                    bytes = await Http.GetByteArrayAsync(artUrl).ConfigureAwait(false);
            }
            if (bytes is not null) color = AlbumColorPicker.PickFromImageBytes(bytes);
        }
        catch { /* 封面拿不到就算了 */ }

        if (!forTrack.SameSong(Track)) return; // 已经切歌，丢弃
        if (color != AlbumColor)
        {
            AlbumColor = color;
            AlbumColorChanged?.Invoke(this, EventArgs.Empty);
        }
    }

    private async Task ReanchorFromPlayerAsync(PlayerState state)
    {
        try
        {
            var posObj = await state.Player.GetAsync("Position").ConfigureAwait(false);
            if (posObj is long posUs && CurrentName() == state.Name)
                Reanchor(TimeSpan.FromMicroseconds(posUs));
        }
        catch { /* 播放器不支持 Position 时保持旧锚点 */ }
    }

    private void Reanchor(TimeSpan pos)
    {
        lock (_lock)
        {
            _anchorPosition = pos;
            _anchorTimestamp = Stopwatch.GetTimestamp();
            if (Track is { } t)
            {
                // 时长有时晚于元数据到达，这里不处理（MPRIS 元数据自带 length）
                _ = t;
            }
        }
        PlaybackChanged?.Invoke(this, EventArgs.Empty);
    }

    private void SetPlaying(bool playing)
    {
        lock (_lock)
        {
            if (IsPlaying == playing) return;
            var current = Position; // 注意：此处已持锁，Position 内部会再次加锁（Lock 可重入）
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

    private static string GetString(IDictionary<string, object> meta, string key) =>
        meta.TryGetValue(key, out var v) && v is string s ? s : "";

    private static string? GetStringOrNull(IDictionary<string, object> meta, string key) =>
        meta.TryGetValue(key, out var v) && v is string s && s.Length > 0 ? s : null;

    public void Dispose()
    {
        try { _nameOwnerSub?.Dispose(); } catch { }
        List<PlayerState> states;
        lock (_lock) { states = _players.Values.ToList(); _players.Clear(); }
        foreach (var s in states) s.DisposeSubs();
        _connection?.Dispose();
    }
}
