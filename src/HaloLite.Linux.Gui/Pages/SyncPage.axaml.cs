using Avalonia.Controls;
using Avalonia.Media;
using Avalonia.Threading;
using HaloLite.Core.Protocol;

namespace HaloLite.Linux.Gui.Pages;

public partial class SyncPage : UserControl
{
    private static readonly (string Label, TextLayout Value)[] Layouts =
    [
        ("居中", TextLayout.Center),
        ("左对齐", TextLayout.Left),
        ("右对齐", TextLayout.Right),
        ("拉伸", TextLayout.Stretch),
        ("滚动", TextLayout.ScrollRightToLeft),
    ];

    private static readonly (string Label, Scene Value)[] Scenes =
    [
        ("时钟", Scene.Clock), ("游戏", Scene.Game), ("工作", Scene.Work), ("阅读", Scene.Read),
        ("猫", Scene.Cats), ("狗", Scene.Dogs), ("表情包", Scene.Memes), ("赛博", Scene.Cyber), ("波浪", Scene.Waves),
    ];

    private static readonly (string Label, double? Seconds)[] Delays =
    [
        ("不切回", null), ("3 秒", 3), ("5 秒", 5), ("10 秒", 10), ("30 秒", 30),
    ];

    private static readonly (string Label, AmbientEffect Value)[] AlbumEffects =
    [
        ("呼吸", AmbientEffect.Breathing), ("静态", AmbientEffect.Static),
    ];

    private static readonly (string Label, AmbientBrightness Value)[] AlbumBrightnessLevels =
    [
        ("低", AmbientBrightness.Low), ("中", AmbientBrightness.Medium), ("高", AmbientBrightness.High),
    ];

    private bool _loading = true;
    private readonly DispatcherTimer _timer;

    public SyncPage()
    {
        InitializeComponent();
        var opt = EngineHost.Options;

        LayoutCombo.ItemsSource = Layouts.Select(x => x.Label).ToList();
        LayoutCombo.SelectedIndex = Math.Max(0, Array.FindIndex(Layouts, x => x.Value == opt.LyricLayout));
        RestoreSceneCombo.ItemsSource = Scenes.Select(x => x.Label).ToList();
        RestoreSceneCombo.SelectedIndex = Math.Max(0, Array.FindIndex(Scenes, x => x.Value == opt.RestoreScene));
        RestoreDelayCombo.ItemsSource = Delays.Select(x => x.Label).ToList();
        RestoreDelayCombo.SelectedIndex = Math.Max(0, Array.FindIndex(Delays,
            x => x.Seconds is null ? opt.RestoreSceneDelay is null
                                   : opt.RestoreSceneDelay is { } d && Math.Abs(d.TotalSeconds - x.Seconds.Value) < 0.5));

        AlbumEffectCombo.ItemsSource = AlbumEffects.Select(x => x.Label).ToList();
        AlbumEffectCombo.SelectedIndex = Math.Max(0, Array.FindIndex(AlbumEffects, x => x.Value == opt.AlbumAmbientEffect));
        AlbumBrightnessCombo.ItemsSource = AlbumBrightnessLevels.Select(x => x.Label).ToList();
        AlbumBrightnessCombo.SelectedIndex = Math.Max(0, Array.FindIndex(AlbumBrightnessLevels, x => x.Value == opt.AlbumAmbientBrightness));
        AlbumSpeedSlider.Value = opt.AlbumAmbientSpeed;
        AlbumSpeedValue.Text = opt.AlbumAmbientSpeed.ToString();

        PushSwitch.IsChecked = EngineHost.Data.PushEnabled;
        TitleSwitch.IsChecked = opt.ShowTitleWhenNoLyrics;
        AmbientSyncSwitch.IsChecked = opt.SyncAmbientWithAlbumColor;
        ScreenSyncSwitch.IsChecked = opt.SyncScreenWithAlbumColor;
        OffsetSlider.Value = opt.OffsetMs;
        OffsetValue.Text = $"{opt.OffsetMs} ms";
        TextColorHex.Text = opt.TextColor.ToString();
        TextColorPreview.Background = new SolidColorBrush(UiHelpers.ToColor(opt.TextColor));
        TextColorSwatches.Children.Add(UiHelpers.CreateSwatches(c =>
        {
            SetTextColor(c);
        }));

        AlbumEffectCombo.SelectionChanged += (_, _) => { if (!_loading && AlbumEffectCombo.SelectedIndex >= 0) { opt.AlbumAmbientEffect = AlbumEffects[AlbumEffectCombo.SelectedIndex].Value; EngineHost.Save(); } };
        AlbumBrightnessCombo.SelectionChanged += (_, _) => { if (!_loading && AlbumBrightnessCombo.SelectedIndex >= 0) { opt.AlbumAmbientBrightness = AlbumBrightnessLevels[AlbumBrightnessCombo.SelectedIndex].Value; EngineHost.Save(); } };
        AlbumSpeedSlider.PropertyChanged += (_, e) =>
        {
            if (_loading || e.Property != Slider.ValueProperty) return;
            opt.AlbumAmbientSpeed = (int)AlbumSpeedSlider.Value;
            AlbumSpeedValue.Text = opt.AlbumAmbientSpeed.ToString();
            EngineHost.Save();
        };
        PushSwitch.IsCheckedChanged += (_, _) => { if (!_loading && PushSwitch.IsChecked is { } b) { EngineHost.Data.PushEnabled = b; if (EngineHost.Engine is { } e) e.PushEnabled = b; EngineHost.Save(); } };
        TitleSwitch.IsCheckedChanged += (_, _) => { if (!_loading && TitleSwitch.IsChecked is { } b) { opt.ShowTitleWhenNoLyrics = b; EngineHost.Save(); } };
        AmbientSyncSwitch.IsCheckedChanged += (_, _) => { if (!_loading && AmbientSyncSwitch.IsChecked is { } b) { opt.SyncAmbientWithAlbumColor = b; EngineHost.Save(); } };
        ScreenSyncSwitch.IsCheckedChanged += (_, _) => { if (!_loading && ScreenSyncSwitch.IsChecked is { } b) { opt.SyncScreenWithAlbumColor = b; EngineHost.Save(); } };
        LayoutCombo.SelectionChanged += (_, _) => { if (!_loading && LayoutCombo.SelectedIndex >= 0) { opt.LyricLayout = Layouts[LayoutCombo.SelectedIndex].Value; EngineHost.Save(); } };
        RestoreSceneCombo.SelectionChanged += (_, _) => { if (!_loading && RestoreSceneCombo.SelectedIndex >= 0) { opt.RestoreScene = Scenes[RestoreSceneCombo.SelectedIndex].Value; EngineHost.Save(); } };
        RestoreDelayCombo.SelectionChanged += (_, _) =>
        {
            if (_loading || RestoreDelayCombo.SelectedIndex < 0) return;
            var s = Delays[RestoreDelayCombo.SelectedIndex].Seconds;
            opt.RestoreSceneDelay = s is null ? null : TimeSpan.FromSeconds(s.Value);
            EngineHost.Save();
        };
        OffsetSlider.PropertyChanged += (_, e) =>
        {
            if (_loading || e.Property != Slider.ValueProperty) return;
            opt.OffsetMs = (int)OffsetSlider.Value;
            OffsetValue.Text = $"{opt.OffsetMs} ms";
            EngineHost.Save();
        };
        TextColorHex.LostFocus += (_, _) =>
        {
            if (Rgb.TryParse(TextColorHex.Text, out var c)) SetTextColor(c);
            else TextColorHex.Text = opt.TextColor.ToString();
        };
        RefreshPlayersBtn.Click += (_, _) => RefreshPlayers();
        PlayerCombo.SelectionChanged += (_, _) =>
        {
            if (_loading) return;
            var item = PlayerCombo.SelectedItem as string;
            var value = item is null or "自动" ? null : item;
            EngineHost.Options.PreferredAppId = value;
            EngineHost.Engine?.SetPreferredAppId(value);
            EngineHost.Save();
        };

        _loading = false;
        RefreshPlayers();
        RefreshStatus();
        EngineHost.Changed += (_, _) => Dispatcher.UIThread.Post(() => { RefreshPlayers(); RefreshStatus(); });
        if (EngineHost.Engine is { } eng)
            eng.StateChanged += (_, _) => Dispatcher.UIThread.Post(RefreshStatus);
        _timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        _timer.Tick += (_, _) => RefreshStatus();
        _timer.Start();
    }

    private void SetTextColor(Rgb c)
    {
        EngineHost.Options.TextColor = c;
        TextColorHex.Text = c.ToString();
        TextColorPreview.Background = new SolidColorBrush(UiHelpers.ToColor(c));
        EngineHost.Save();
    }

    private void RefreshPlayers()
    {
        var sessions = EngineHost.Engine?.GetMediaSessions() ?? [];
        var items = new List<string> { "自动" };
        items.AddRange(sessions);
        var current = EngineHost.Options.PreferredAppId;
        PlayerCombo.ItemsSource = items;
        PlayerCombo.SelectedItem = current is not null && items.Contains(current) ? current : "自动";
    }

    private void RefreshStatus()
    {
        if (EngineHost.StartError is { } err)
        {
            StatusLine.Text = $"引擎未启动：{err}（请在桌面会话内运行）";
            return;
        }
        var engine = EngineHost.Engine;
        if (engine is null) { StatusLine.Text = "引擎启动中…"; return; }

        var dev = engine.Device;
        StatusDevice.Text = dev is { IsConnected: true } ? $"{dev.Product}（{dev.Path}）" : "未连接";
        StatusPlayer.Text = engine.CurrentTrack?.AppId ?? "—";
        StatusTrack.Text = engine.CurrentTrack?.ToString() ?? "—";
        StatusLyric.Text = engine.CurrentText ?? "—";
        var state = UiHelpers.StatusText(engine.Status);
        if (engine.LyricsSource is { } src) state += $" · 歌词来源 {src}";
        StatusState.Text = state;
        StatusLine.Text = "";
    }
}
