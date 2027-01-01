using System.Diagnostics;
using System.Reflection;
using HaloLite.Core.Config;
using HaloLite.Core.Ipc;
using HaloLite.Core.Protocol;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;

namespace HaloLite.Pages;

public sealed partial class SettingsPage : Page
{
    private bool _initializing = true;
    private string _cacheDir = Path.Combine(AppSettings.SettingsDir, "lyrics");

    public SettingsPage()
    {
        InitializeComponent();
    }

    private async void Page_Loaded(object sender, RoutedEventArgs e)
    {
        _initializing = true;
        App.CurrentApp.ReloadLocalSettings();
        var s = App.CurrentApp.Settings;

        SyncAmbientAlbumToggle.IsOn = s.SyncAmbientWithAlbumColor;
        SelectByTag(AlbumEffectCombo, s.AlbumAmbientEffect.ToString());
        SelectByTag(AlbumBrightnessCombo, s.AlbumAmbientBrightness.ToString());
        AlbumSpeedBox.Value = Math.Clamp(s.AlbumAmbientSpeed, 1, 10);
        UpdateAlbumAmbientControlsState();
        SyncScreenAlbumToggle.IsOn = s.SyncScreenWithAlbumColor;
        SelectByTag(LayoutCombo, s.LyricLayout.ToString());
        ShowTitleToggle.IsOn = s.ShowTitleWhenNoLyrics;
        AutoRestoreToggle.IsOn = s.AutoRestoreScene;
        SelectByTag(RestoreSceneCombo, s.RestoreScene.ToString());
        RestoreDelayBox.Value = s.RestoreDelaySeconds;
        AutoSyncTimeToggle.IsOn = s.AutoSyncTime;
        AutoStartToggle.IsOn = AppSettings.GetAutoStart();

        await PopulatePlayersAsync();
        UpdateCacheInfo();
        var ver = typeof(App).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion?.Split('+')[0] ?? "1.0.0";
        VersionText.Text = $"v{ver}";
        var icoPath = Path.Combine(AppContext.BaseDirectory, "HaloLite.ico");
        if (File.Exists(icoPath))
            AboutIcon.Source = new BitmapImage(new Uri(icoPath));
        _initializing = false;
    }

    private async Task PopulatePlayersAsync()
    {
        var current = App.CurrentApp.Settings.PreferredAppId;
        var resp = await HaloIpc.SendAsync(new IpcRequest("get_sessions"));
        var sessions = resp.Ok && resp.Sessions is not null ? resp.Sessions : [];

        PlayerCombo.Items.Clear();
        PlayerCombo.Items.Add(new ComboBoxItem { Content = "自动（当前活动）", Tag = "" });

        int selectedIndex = 0;
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        if (!string.IsNullOrWhiteSpace(current))
        {
            seen.Add(current);
            PlayerCombo.Items.Add(new ComboBoxItem { Content = current, Tag = current });
            selectedIndex = 1;
        }

        foreach (var id in sessions)
        {
            if (seen.Add(id))
                PlayerCombo.Items.Add(new ComboBoxItem { Content = id, Tag = id });
        }
        PlayerCombo.SelectedIndex = selectedIndex;
    }

    private async void RefreshPlayers_Click(object sender, RoutedEventArgs e)
    {
        _initializing = true;
        await PopulatePlayersAsync();
        _initializing = false;
    }

    private static async Task SaveAndNotifyAsync()
    {
        App.CurrentApp.Settings.Save();
        await HaloIpc.SendAsync(new IpcRequest("reload_settings"));
    }

    private void UpdateAlbumAmbientControlsState()
    {
        bool enabled = SyncAmbientAlbumToggle.IsOn;
        AlbumEffectCombo.IsEnabled = enabled;
        AlbumBrightnessCombo.IsEnabled = enabled;
        bool isBreathing = (AlbumEffectCombo.SelectedItem as ComboBoxItem)?.Tag as string == nameof(AmbientEffect.Breathing);
        AlbumSpeedBox.IsEnabled = enabled && isBreathing;
    }

    private async void SyncAmbientAlbumToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        App.CurrentApp.Settings.SyncAmbientWithAlbumColor = SyncAmbientAlbumToggle.IsOn;
        UpdateAlbumAmbientControlsState();
        await SaveAndNotifyAsync();
    }

    private async void AlbumAmbientOption_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (_initializing) return;
        var s = App.CurrentApp.Settings;
        if (AlbumEffectCombo.SelectedItem is ComboBoxItem { Tag: string ef } && Enum.TryParse<AmbientEffect>(ef, out var effect))
            s.AlbumAmbientEffect = effect;
        if (AlbumBrightnessCombo.SelectedItem is ComboBoxItem { Tag: string br } && Enum.TryParse<AmbientBrightness>(br, out var brightness))
            s.AlbumAmbientBrightness = brightness;
        UpdateAlbumAmbientControlsState();
        await SaveAndNotifyAsync();
    }

    private async void AlbumSpeedBox_ValueChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (_initializing || double.IsNaN(args.NewValue)) return;
        App.CurrentApp.Settings.AlbumAmbientSpeed = Math.Clamp((int)Math.Round(args.NewValue), 1, 10);
        await SaveAndNotifyAsync();
    }

    private async void SyncScreenAlbumToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        App.CurrentApp.Settings.SyncScreenWithAlbumColor = SyncScreenAlbumToggle.IsOn;
        await SaveAndNotifyAsync();
    }

    private async void LayoutCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_initializing || LayoutCombo.SelectedItem is not ComboBoxItem { Tag: string tag }) return;
        if (!Enum.TryParse<TextLayout>(tag, out var layout)) return;
        App.CurrentApp.Settings.LyricLayout = layout;
        await SaveAndNotifyAsync();
    }

    private async void ShowTitleToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        App.CurrentApp.Settings.ShowTitleWhenNoLyrics = ShowTitleToggle.IsOn;
        await SaveAndNotifyAsync();
    }

    private async void PlayerCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_initializing || PlayerCombo.SelectedItem is not ComboBoxItem { Tag: string tag }) return;
        App.CurrentApp.Settings.PreferredAppId = string.IsNullOrWhiteSpace(tag) ? null : tag;
        await SaveAndNotifyAsync();
    }

    private async void AutoRestoreToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        await SaveRestoreOptionsAsync();
    }

    private async void RestoreSceneCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_initializing) return;
        await SaveRestoreOptionsAsync();
    }

    private async void RestoreDelayBox_ValueChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (_initializing || double.IsNaN(args.NewValue)) return;
        await SaveRestoreOptionsAsync();
    }

    private async Task SaveRestoreOptionsAsync()
    {
        var s = App.CurrentApp.Settings;
        s.AutoRestoreScene = AutoRestoreToggle.IsOn;
        s.RestoreDelaySeconds = Math.Clamp((int)Math.Round(RestoreDelayBox.Value), 1, 300);
        if (RestoreSceneCombo.SelectedItem is ComboBoxItem { Tag: string tag } && Enum.TryParse<Scene>(tag, out var sc))
            s.RestoreScene = sc;
        await SaveAndNotifyAsync();
    }

    private async void AutoSyncTimeToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        App.CurrentApp.Settings.AutoSyncTime = AutoSyncTimeToggle.IsOn;
        await SaveAndNotifyAsync();
    }

    private void AutoStartToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        AppSettings.SetAutoStart(AutoStartToggle.IsOn);
    }

    private void UpdateCacheInfo()
    {
        if (!Directory.Exists(_cacheDir)) { CacheInfoText.Text = "暂无缓存"; return; }
        var files = Directory.GetFiles(_cacheDir);
        long bytes = files.Sum(f => new FileInfo(f).Length);
        CacheInfoText.Text = $"已缓存 {files.Length} 个文件，共 {bytes / 1024.0:F1} KB";
    }

    private void OpenCacheDir_Click(object sender, RoutedEventArgs e)
    {
        Directory.CreateDirectory(_cacheDir);
        Process.Start(new ProcessStartInfo("explorer.exe", _cacheDir) { UseShellExecute = true });
    }

    private void ClearCache_Click(object sender, RoutedEventArgs e)
    {
        if (Directory.Exists(_cacheDir))
        {
            foreach (var f in Directory.GetFiles(_cacheDir))
                try { File.Delete(f); } catch { }
        }
        UpdateCacheInfo();
    }

    private async void ShowEula_Click(object sender, RoutedEventArgs e)
    {
        var eulaPath = Path.Combine(AppContext.BaseDirectory, "EULA.txt");
        var eula = File.Exists(eulaPath)
            ? File.ReadAllText(eulaPath)
            : "本软件基于 MITNC-1.0（MIT + No Claude）协议开源，按“现状”免费提供，与漫步者（EDIFIER）无任何官方关联。完整用户协议请见安装目录或 GitHub 仓库中的 EULA.txt。";

        var dialog = new ContentDialog
        {
            Title = "用户协议（EULA）与免责声明",
            Content = new ScrollViewer
            {
                MaxHeight = 420,
                Content = new TextBlock { Text = eula, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true }
            },
            CloseButtonText = "我知道了",
            XamlRoot = XamlRoot,
        };
        await dialog.ShowAsync();
    }

    private async void ExitAll_Click(object sender, RoutedEventArgs e)
    {
        await HaloIpc.SendAsync(new IpcRequest("exit"));
        Application.Current.Exit();
    }

    private static void SelectByTag(ComboBox combo, string tag)
    {
        foreach (var item in combo.Items)
        {
            if (item is ComboBoxItem ci && Equals(ci.Tag, tag)) { combo.SelectedItem = ci; return; }
        }
        if (combo.Items.Count > 0) combo.SelectedIndex = 0;
    }
}
