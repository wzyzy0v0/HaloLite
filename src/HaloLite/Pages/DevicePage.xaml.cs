using HaloLite.Core.Ipc;
using HaloLite.Core.Protocol;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Windows.UI;

namespace HaloLite.Pages;

public sealed partial class DevicePage : Page
{
    private bool _initializing = true;
    private CancellationTokenSource? _volumeDebounce;

    public DevicePage()
    {
        InitializeComponent();
    }

    private async void Page_Loaded(object sender, RoutedEventArgs e)
    {
        _initializing = true;
        App.CurrentApp.ReloadLocalSettings();
        var s = App.CurrentApp.Settings;

        UpdateColorButton(ScreenColorSwatch, ScreenColorLabel, s.TextColorHex);
        UpdateColorButton(AmbientColorSwatch, AmbientColorLabel, s.AmbientColorHex);
        AmbientPowerToggle.IsOn = s.AmbientEnabled;
        SelectByTag(EffectCombo, s.AmbientEffect.ToString());
        SelectByTag(BrightnessCombo, s.AmbientBrightness.ToString());
        SpeedSlider.Value = Math.Clamp(s.AmbientSpeed, 1, 10);

        _initializing = false;
        await ReadVolumeAsync();
    }

    private async Task ReadVolumeAsync()
    {
        var resp = await HaloIpc.SendAsync(new IpcRequest("get_volume"));
        if (resp.Ok && resp.VolumeCurrent is { } cur && resp.VolumeMax is { } max)
        {
            _initializing = true;
            VolumeSlider.Value = cur;
            VolumeValueText.Text = $"{cur} / {max}";
            _initializing = false;
        }
        else
        {
            VolumeValueText.Text = "未连接";
        }
    }

    private async void ReadVolume_Click(object sender, RoutedEventArgs e) => await ReadVolumeAsync();

    private void VolumeSlider_ValueChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (_initializing) return;
        int target = (int)Math.Round(e.NewValue);
        VolumeValueText.Text = $"{target} / 16";

        _volumeDebounce?.Cancel();
        var cts = _volumeDebounce = new CancellationTokenSource();
        _ = Task.Run(async () =>
        {
            try
            {
                await Task.Delay(120, cts.Token);
                var resp = await HaloIpc.SendAsync(new IpcRequest("set_volume", IntVal: target), ct: cts.Token);
                DispatcherQueue.TryEnqueue(() => ShowHint(resp.Ok ? $"硬件音量已设为 {target}" : (resp.Error ?? "设置失败")));
            }
            catch (OperationCanceledException) { }
        });
    }

    private async void SceneBtn_Click(object sender, RoutedEventArgs e)
    {
        if (sender is not Button { Tag: string tag }) return;
        var resp = await HaloIpc.SendAsync(new IpcRequest("set_scene", StrVal: tag, StrVal2: App.CurrentApp.Settings.TextColorHex));
        ShowHint(resp.Ok ? $"已切换场景：{tag}" : (resp.Error ?? "切换失败"));
    }

    private async void SyncScreenColor_Click(object sender, RoutedEventArgs e)
    {
        var resp = await HaloIpc.SendAsync(new IpcRequest("sync_screen_ambient"));
        if (resp.Ok && resp.ColorHex is { } hex)
        {
            App.CurrentApp.ReloadLocalSettings();
            UpdateColorButton(ScreenColorSwatch, ScreenColorLabel, hex);
            ShowHint($"屏幕颜色已同步为 {hex}");
        }
        else
        {
            ShowHint(resp.Error ?? "同步失败");
        }
    }

    private async void SyncTime_Click(object sender, RoutedEventArgs e)
    {
        var resp = await HaloIpc.SendAsync(new IpcRequest("sync_time"));
        ShowHint(resp.Ok
            ? $"音响时间已同步：{(string.IsNullOrEmpty(resp.Message) ? DateTime.Now.ToString("HH:mm:ss") : resp.Message)}"
            : (resp.Error ?? "时钟同步失败"));
    }

    private async void AmbientPowerToggle_Toggled(object sender, RoutedEventArgs e)
    {
        if (_initializing) return;
        bool on = AmbientPowerToggle.IsOn;
        App.CurrentApp.Settings.AmbientEnabled = on;
        App.CurrentApp.Settings.Save();
        await HaloIpc.SendAsync(new IpcRequest("reload_settings"));
        var resp = await HaloIpc.SendAsync(new IpcRequest("set_ambient_power", BoolVal: on));
        ShowHint(resp.Ok ? (on ? "氛围灯已开启" : "氛围灯已关闭") : (resp.Error ?? "操作失败"));
    }

    private async void ApplyAmbient_Click(object sender, RoutedEventArgs e)
    {
        var s = App.CurrentApp.Settings;
        if (EffectCombo.SelectedItem is ComboBoxItem { Tag: string ef } && Enum.TryParse<AmbientEffect>(ef, out var effect))
            s.AmbientEffect = effect;
        if (BrightnessCombo.SelectedItem is ComboBoxItem { Tag: string br } && Enum.TryParse<AmbientBrightness>(br, out var brightness))
            s.AmbientBrightness = brightness;
        s.AmbientSpeed = (int)Math.Round(SpeedSlider.Value);
        s.AmbientEnabled = true;
        s.Save();

        _initializing = true;
        AmbientPowerToggle.IsOn = true;
        _initializing = false;

        await HaloIpc.SendAsync(new IpcRequest("reload_settings"));
        var resp = await HaloIpc.SendAsync(new IpcRequest("set_ambient",
            StrVal: s.AmbientEffect.ToString(),
            StrVal2: s.AmbientBrightness.ToString(),
            StrVal3: s.AmbientColorHex,
            IntVal: s.AmbientSpeed));
        ShowHint(resp.Ok ? "氛围灯已应用" : (resp.Error ?? "应用失败"));
    }

    private async void SendCustomText_Click(object sender, RoutedEventArgs e)
    {
        var text = CustomTextBox.Text.Trim();
        if (string.IsNullOrEmpty(text)) { ShowHint("请输入文字"); return; }
        var layoutTag = (CustomLayoutCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "Center";
        var resp = await HaloIpc.SendAsync(new IpcRequest("show_text",
            StrVal: text, StrVal2: layoutTag, StrVal3: App.CurrentApp.Settings.TextColorHex));
        ShowHint(resp.Ok ? "已发送到像素屏" : (resp.Error ?? "发送失败"));
    }

    private void PickScreenColor_Click(object sender, RoutedEventArgs e)
    {
        ShowColorFlyout(ScreenColorBtn, App.CurrentApp.Settings.TextColorHex, async rgb =>
        {
            var hex = rgb.ToString();
            App.CurrentApp.Settings.TextColorHex = hex;
            App.CurrentApp.Settings.Save();
            UpdateColorButton(ScreenColorSwatch, ScreenColorLabel, hex);
            await HaloIpc.SendAsync(new IpcRequest("reload_settings"));
            var resp = await HaloIpc.SendAsync(new IpcRequest("set_screen_color", StrVal: hex));
            ShowHint(resp.Ok ? $"屏幕颜色已设为 {hex}" : (resp.Error ?? "设置失败"));
        });
    }

    private void PickAmbientColor_Click(object sender, RoutedEventArgs e)
    {
        ShowColorFlyout(AmbientColorBtn, App.CurrentApp.Settings.AmbientColorHex, rgb =>
        {
            var hex = rgb.ToString();
            App.CurrentApp.Settings.AmbientColorHex = hex;
            App.CurrentApp.Settings.Save();
            UpdateColorButton(AmbientColorSwatch, AmbientColorLabel, hex);
            return Task.CompletedTask;
        });
    }

    private static void ShowColorFlyout(FrameworkElement target, string initialHex, Func<Rgb, Task> onConfirm)
    {
        var init = Rgb.TryParse(initialHex, out var c) ? c : new Rgb(0x66, 0xAF, 0xFF);
        var picker = new ColorPicker
        {
            Color = Color.FromArgb(255, init.R, init.G, init.B),
            IsAlphaEnabled = false,
            IsMoreButtonVisible = false,
            IsColorSliderVisible = true,
            IsColorChannelTextInputVisible = false,
            IsHexInputVisible = true,
        };
        var flyout = new Flyout();
        var okBtn = new Button { Content = "确定", HorizontalAlignment = HorizontalAlignment.Right };
        okBtn.Click += async (_, _) =>
        {
            flyout.Hide();
            var sel = picker.Color;
            await onConfirm(new Rgb(sel.R, sel.G, sel.B));
        };
        flyout.Content = new StackPanel { Spacing = 10, Children = { picker, okBtn } };
        flyout.ShowAt(target);
    }

    private static void UpdateColorButton(Border swatch, TextBlock label, string hex)
    {
        var rgb = Rgb.TryParse(hex, out var c) ? c : new Rgb(0x66, 0xAF, 0xFF);
        swatch.Background = new SolidColorBrush(Color.FromArgb(255, rgb.R, rgb.G, rgb.B));
        label.Text = rgb.ToString();
    }

    private static void SelectByTag(ComboBox combo, string tag)
    {
        foreach (var item in combo.Items)
        {
            if (item is ComboBoxItem ci && Equals(ci.Tag, tag)) { combo.SelectedItem = ci; return; }
        }
        if (combo.Items.Count > 0) combo.SelectedIndex = 0;
    }

    private void ShowHint(string msg) => ActionHintText.Text = msg;
}
