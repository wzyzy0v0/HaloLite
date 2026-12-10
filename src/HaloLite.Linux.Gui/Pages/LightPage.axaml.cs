using Avalonia.Controls;
using Avalonia.Media;
using HaloLite.Core.Protocol;
using HaloLite.Linux.Hid;

namespace HaloLite.Linux.Gui.Pages;

public partial class LightPage : UserControl
{
    private static readonly (string Label, AmbientEffect Value)[] Effects =
    [
        ("呼吸", AmbientEffect.Breathing), ("色彩潮汐", AmbientEffect.ColorTide), ("静态", AmbientEffect.Static),
        ("涟漪", AmbientEffect.Ripple), ("流光", AmbientEffect.Flow), ("律动", AmbientEffect.Dynamic),
    ];

    private static readonly (string Label, AmbientBrightness Value)[] BrightnessLevels =
    [
        ("低", AmbientBrightness.Low), ("中", AmbientBrightness.Medium), ("高", AmbientBrightness.High),
    ];

    private static readonly (string Label, Scene Value)[] Scenes =
    [
        ("时钟", Scene.Clock), ("游戏", Scene.Game), ("工作", Scene.Work), ("阅读", Scene.Read),
        ("猫", Scene.Cats), ("狗", Scene.Dogs), ("表情包", Scene.Memes), ("赛博", Scene.Cyber), ("波浪", Scene.Waves),
    ];

    private Rgb _screenColor;
    private bool _loading = true;

    public LightPage()
    {
        InitializeComponent();
        var opt = EngineHost.Options;
        _screenColor = opt.TextColor;

        EffectCombo.ItemsSource = Effects.Select(x => x.Label).ToList();
        EffectCombo.SelectedIndex = Math.Max(0, Array.FindIndex(Effects, x => x.Value == opt.AmbientEffect));
        BrightnessCombo.ItemsSource = BrightnessLevels.Select(x => x.Label).ToList();
        BrightnessCombo.SelectedIndex = Math.Max(0, Array.FindIndex(BrightnessLevels, x => x.Value == opt.AmbientBrightness));
        AmbientPowerSwitch.IsChecked = opt.AmbientEnabled;
        SpeedSlider.Value = opt.AmbientSpeed;
        SpeedValue.Text = opt.AmbientSpeed.ToString();
        AmbientColorHex.Text = EngineHost.Data.AmbientColor.ToString();
        AmbientColorPreview.Background = new SolidColorBrush(UiHelpers.ToColor(EngineHost.Data.AmbientColor));
        AmbientColorSwatches.Children.Add(UiHelpers.CreateSwatches(SetAmbientColor));
        ScreenColorSwatches.Children.Add(UiHelpers.CreateSwatches(c => _screenColor = c));

        foreach (var (label, scene) in Scenes)
        {
            var s = scene;
            var btn = new Button { Content = label, Classes = { "flat" }, Margin = new Avalonia.Thickness(0, 0, 8, 8) };
            btn.Click += async (_, _) => await RunAsync("切换场景", async d =>
            {
                await d.SetSceneAsync(s, EngineHost.Options.TextColor);
                return $"已切换到「{label}」场景";
            });
            SceneButtons.Children.Add(btn);
        }

        AmbientPowerSwitch.IsCheckedChanged += async (_, _) =>
        {
            if (_loading || AmbientPowerSwitch.IsChecked is not { } on) return;
            opt.AmbientEnabled = on;
            EngineHost.Save();
            await RunAsync("氛围灯电源", async d =>
            {
                await d.SetAmbientPowerAsync(on);
                return on ? "氛围灯已打开" : "氛围灯已关闭";
            });
        };
        EffectCombo.SelectionChanged += (_, _) => { if (!_loading && EffectCombo.SelectedIndex >= 0) { opt.AmbientEffect = Effects[EffectCombo.SelectedIndex].Value; EngineHost.Save(); } };
        BrightnessCombo.SelectionChanged += (_, _) => { if (!_loading && BrightnessCombo.SelectedIndex >= 0) { opt.AmbientBrightness = BrightnessLevels[BrightnessCombo.SelectedIndex].Value; EngineHost.Save(); } };
        SpeedSlider.PropertyChanged += (_, e) =>
        {
            if (_loading || e.Property != Slider.ValueProperty) return;
            opt.AmbientSpeed = (int)SpeedSlider.Value;
            SpeedValue.Text = opt.AmbientSpeed.ToString();
            EngineHost.Save();
        };
        AmbientColorHex.LostFocus += (_, _) =>
        {
            if (Rgb.TryParse(AmbientColorHex.Text, out var c)) SetAmbientColor(c);
            else AmbientColorHex.Text = EngineHost.Data.AmbientColor.ToString();
        };
        ApplyAmbientBtn.Click += async (_, _) => await RunAsync("应用氛围灯", async d =>
        {
            var o = EngineHost.Options;
            await d.SetAmbientAsync(o.AmbientEffect, EngineHost.Data.AmbientColor, o.AmbientBrightness, o.AmbientSpeed);
            return "氛围灯已更新";
        });
        ReadAmbientBtn.Click += async (_, _) => await RunAsync("读取灯光颜色", async d =>
        {
            var c = await d.GetAmbientColorAsync();
            if (c is null) return "设备无响应";
            AmbientReadback.Text = $"当前氛围灯颜色：{c.Value}";
            return "";
        });
        ApplyScreenColorBtn.Click += async (_, _) => await RunAsync("设置屏幕主题色", async d =>
        {
            await d.SetScreenColorAsync(_screenColor);
            return $"屏幕主题色已设为 {_screenColor}";
        });
        SyncScreenBtn.Click += async (_, _) => await RunAsync("同步屏幕颜色", async d =>
            await d.SyncScreenColorWithAmbientAsync() ? "已同步氛围灯颜色到屏幕" : "读取氛围灯颜色失败");
        VolumeSlider.PropertyChanged += (_, e) =>
        {
            if (e.Property == Slider.ValueProperty) VolumeValue.Text = $"{(int)VolumeSlider.Value}/16";
        };
        VolumeQueryBtn.Click += async (_, _) => await RunAsync("查询音量", async d =>
        {
            var v = await d.GetVolumeAsync();
            if (v is null) return "设备无响应";
            VolumeSlider.Value = v.Value.Current;
            VolumeValue.Text = $"{v.Value.Current}/{v.Value.Maximum}";
            return "";
        });
        VolumeSetBtn.Click += async (_, _) => await RunAsync("设置音量", async d =>
        {
            int target = (int)VolumeSlider.Value;
            bool ok = await d.SetVolumeAsync(target);
            return ok ? $"音量已设为 {target}（回读一致）" : "设置后回读不一致";
        });

        _loading = false;
    }

    private void SetAmbientColor(Rgb c)
    {
        EngineHost.Data.AmbientColor = c;
        AmbientColorHex.Text = c.ToString();
        AmbientColorPreview.Background = new SolidColorBrush(UiHelpers.ToColor(c));
        EngineHost.Save();
    }

    /// <summary>统一的设备操作包装：取引擎设备、执行、把结果/错误写到状态行。</summary>
    private async Task RunAsync(string what, Func<HidrawDevice, Task<string>> action)
    {
        try
        {
            var engine = EngineHost.Engine ?? throw new InvalidOperationException("引擎未启动");
            var device = await engine.GetDeviceAsync() ?? throw new InvalidOperationException("未连接设备");
            var message = await action(device);
            if (!string.IsNullOrEmpty(message)) StatusLine.Text = message;
        }
        catch (Exception ex)
        {
            StatusLine.Text = $"{what}失败：{ex.Message}";
        }
    }
}
