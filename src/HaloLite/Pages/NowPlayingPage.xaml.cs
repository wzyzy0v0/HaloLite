using HaloLite.Core.Ipc;
using HaloLite.Core.Protocol;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.UI;

namespace HaloLite.Pages;

public sealed partial class NowPlayingPage : Page
{
    private readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromMilliseconds(500) };
    private bool _syncingUi;
    private int _currentOffsetMs;
    private bool _polling;

    public NowPlayingPage()
    {
        InitializeComponent();
        _timer.Tick += async (_, _) => await PollAsync();
    }

    private async void Page_Loaded(object sender, RoutedEventArgs e)
    {
        await PollAsync();
        _timer.Start();
    }

    private void Page_Unloaded(object sender, RoutedEventArgs e)
    {
        _timer.Stop();
    }

    private async Task PollAsync()
    {
        if (_polling) return;
        _polling = true;
        try
        {
            var resp = await HaloIpc.SendAsync(new IpcRequest("get_state"), timeoutMs: 800);
            if (resp.Ok && resp.Snapshot is { } snap)
            {
                ApplySnapshot(snap);
            }
            else
            {
                StatusSubText.Text = "后台服务未连接";
                DeviceStatusText.Text = resp.Error ?? "请重新启动 HaloLite";
                DeviceIcon.Foreground = new SolidColorBrush(Colors.IndianRed);
            }
        }
        finally { _polling = false; }
    }

    private void ApplySnapshot(EngineSnapshot s)
    {
        _syncingUi = true;
        PushToggle.IsOn = s.LyricsPushEnabled;
        _syncingUi = false;

        _currentOffsetMs = s.OffsetMs;

        if (Rgb.TryParse(s.EffectiveColorHex, out var rgb))
            PreviewText.Foreground = new SolidColorBrush(Color.FromArgb(255, rgb.R, rgb.G, rgb.B));

        PreviewText.Text = string.IsNullOrWhiteSpace(s.CurrentText)
            ? (s.Status == "Paused" ? "已暂停播放" : "等待播放音乐...")
            : s.CurrentText;

        var statusLabel = s.Status switch
        {
            "NoDevice" => "未检测到花再音响（请确认数据线连接并关闭 TempoHub）",
            "Idle" => "待机中",
            "Searching" => "正在搜索歌词...",
            "Lyrics" => $"歌词同步中 · 来源：{s.LyricsSource ?? "未知"}",
            "NoLyrics" => "未找到匹配歌词（已显示歌名）",
            "Paused" => "已暂停",
            _ => s.Status,
        };
        if (!s.LyricsPushEnabled) statusLabel = "歌词推送已暂停";
        StatusSubText.Text = statusLabel;

        if (!string.IsNullOrEmpty(s.TrackTitle))
        {
            TrackTitleText.Text = s.TrackTitle;
            var parts = new List<string>();
            if (!string.IsNullOrEmpty(s.TrackArtist)) parts.Add(s.TrackArtist);
            if (!string.IsNullOrEmpty(s.TrackAlbum)) parts.Add(s.TrackAlbum);
            if (!string.IsNullOrEmpty(s.TrackAppId)) parts.Add(s.TrackAppId);
            TrackMetaText.Text = string.Join(" · ", parts);
        }
        else
        {
            TrackTitleText.Text = "暂无播放曲目";
            TrackMetaText.Text = "打开任意支持系统媒体的音乐播放器即可自动同步";
        }

        if (s.DeviceConnected)
        {
            DeviceStatusText.Text = $"已连接：{s.DeviceProduct}";
            DeviceIcon.Foreground = new SolidColorBrush(Colors.MediumSeaGreen);
        }
        else
        {
            DeviceStatusText.Text = "未连接设备（插入 USB 后将自动重连）";
            DeviceIcon.Foreground = new SolidColorBrush(Colors.IndianRed);
        }

        if (!string.IsNullOrEmpty(s.AlbumColorHex) && Rgb.TryParse(s.AlbumColorHex, out var ac))
        {
            AlbumColorPanel.Visibility = Visibility.Visible;
            AlbumColorDot.Background = new SolidColorBrush(Color.FromArgb(255, ac.R, ac.G, ac.B));
            AlbumColorText.Text = $"封面主色 {ac}";
        }
        else
        {
            AlbumColorPanel.Visibility = Visibility.Collapsed;
        }

        OffsetValueText.Text = s.OffsetMs == 0 ? "偏移: 0 ms" : (s.OffsetMs > 0 ? $"提前 +{s.OffsetMs} ms" : $"延后 {s.OffsetMs} ms");
    }

    private async Task SetOffsetAsync(int ms)
    {
        var resp = await HaloIpc.SendAsync(new IpcRequest("set_offset", IntVal: Math.Clamp(ms, -10000, 10000)));
        if (resp.Ok && resp.Snapshot is { } snap) ApplySnapshot(snap);
    }

    private async void OffsetMinus500_Click(object sender, RoutedEventArgs e) => await SetOffsetAsync(_currentOffsetMs - 500);
    private async void OffsetMinus100_Click(object sender, RoutedEventArgs e) => await SetOffsetAsync(_currentOffsetMs - 100);
    private async void OffsetPlus100_Click(object sender, RoutedEventArgs e) => await SetOffsetAsync(_currentOffsetMs + 100);
    private async void OffsetPlus500_Click(object sender, RoutedEventArgs e) => await SetOffsetAsync(_currentOffsetMs + 500);
    private async void OffsetReset_Click(object sender, RoutedEventArgs e) => await SetOffsetAsync(0);

    private async void PushToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_syncingUi) return;
        var resp = await HaloIpc.SendAsync(new IpcRequest("set_push", BoolVal: PushToggle.IsOn));
        if (resp.Ok && resp.Snapshot is { } snap) ApplySnapshot(snap);
    }

    private async void Refetch_Click(object sender, RoutedEventArgs e) =>
        await HaloIpc.SendAsync(new IpcRequest("refetch"));

    private async void RestoreClock_Click(object sender, RoutedEventArgs e)
    {
        var s = App.CurrentApp.Settings;
        await HaloIpc.SendAsync(new IpcRequest("set_scene", StrVal: s.RestoreScene.ToString(), StrVal2: s.TextColorHex));
    }
}
