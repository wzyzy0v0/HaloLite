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
        SyncScreenAlbumToggle.IsOn = s.SyncScreenWithAlbumColor;
        SelectByTag(LayoutCombo, s.LyricLayout.ToString());
        ShowTitleToggle.IsOn = s.ShowTitleWhenNoLyrics;
        AutoRestoreToggle.IsOn = s.AutoRestoreScene;
        SelectByTag(RestoreSceneCombo, s.RestoreScene.ToString());
        RestoreDelayBox.Value = s.RestoreDelaySeconds;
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

    private async void SyncAmbientAlbumToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        App.CurrentApp.Settings.SyncAmbientWithAlbumColor = SyncAmbientAlbumToggle.IsOn;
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
        const string eula = """
            1. 非官方声明
            本软件为独立开源社区项目，与漫步者（EDIFIER）及其“花再”品牌无任何关联或官方背书。本软件仅通过本地 USB HID 接口发送显示与灯光控制指令，不读取官方账号凭据，也不涉及固件刷写。

            2. 隐私与数据说明
            本软件不收集任何个人身份信息或遥测数据。歌词同步仅将当前歌曲名、歌手、专辑与时长发往第三方公开歌词接口，并缓存在本地目录。

            3. 开源许可
            本软件基于 MIT License 开源，感谢 halo-pixelbar-mcp、HaloPixelToolBox 与 Lyricify-Lyrics-Helper。

            4. 免责声明
            本软件按“现状”（AS IS）免费提供，不提供任何明示或暗示的担保；使用本软件产生的风险由用户自行承担。
            """;

        var dialog = new ContentDialog
        {
            Title = "用户协议与免责声明",
            Content = new ScrollViewer
            {
                MaxHeight = 340,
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
