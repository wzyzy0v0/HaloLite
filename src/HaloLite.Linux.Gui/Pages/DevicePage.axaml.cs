using Avalonia.Controls;
using Avalonia.Threading;
using HaloLite.Core.Protocol;
using HaloLite.Linux.Engine;
using HaloLite.Linux.Hid;

namespace HaloLite.Linux.Gui.Pages;

public partial class DevicePage : UserControl
{
    private static readonly (string Label, TextLayout Value)[] Layouts =
    [
        ("居中", TextLayout.Center),
        ("左对齐", TextLayout.Left),
        ("右对齐", TextLayout.Right),
        ("滚动", TextLayout.ScrollRightToLeft),
    ];

    public DevicePage()
    {
        InitializeComponent();
        SendLayoutCombo.ItemsSource = Layouts.Select(x => x.Label).ToList();
        SendLayoutCombo.SelectedIndex = 0;

        EulaBtn.Click += (_, _) => OpenDoc("EULA.txt");
        LicenseBtn.Click += (_, _) => OpenDoc("LICENSE.txt");
        RefreshProbeBtn.Click += (_, _) => RefreshInfo();
        SendTextBtn.Click += async (_, _) =>
        {
            var text = SendTextBox.Text?.Trim();
            if (string.IsNullOrEmpty(text)) { StatusLine.Text = "先输入文字"; return; }
            var layout = Layouts[Math.Max(0, SendLayoutCombo.SelectedIndex)].Value;
            try
            {
                var engine = EngineHost.Engine ?? throw new InvalidOperationException("引擎未启动");
                var device = await engine.GetDeviceAsync() ?? throw new InvalidOperationException("未连接设备");
                await device.ShowTextAsync(text, layout, EngineHost.Options.TextColor);
                StatusLine.Text = "已发送";
            }
            catch (Exception ex) { StatusLine.Text = $"发送失败：{ex.Message}"; }
        };
        ClearCacheBtn.Click += (_, _) =>
        {
            try
            {
                var dir = EngineHost.Options.CacheDirectory;
                int n = 0;
                if (Directory.Exists(dir))
                {
                    foreach (var f in Directory.EnumerateFiles(dir, "*", SearchOption.AllDirectories))
                    {
                        File.Delete(f);
                        n++;
                    }
                }
                StatusLine.Text = $"已清空 {n} 个缓存文件";
                RefreshInfo();
            }
            catch (Exception ex) { StatusLine.Text = $"清空失败：{ex.Message}"; }
        };

        EngineHost.Changed += (_, _) => Dispatcher.UIThread.Post(RefreshInfo);
        RefreshInfo();
    }

    private void OpenDoc(string fileName)
    {
        // 优先程序自带 docs/，其次 deb 包的 /usr/share/doc/halolite/
        var local = Path.Combine(AppContext.BaseDirectory, "docs", fileName);
        var path = File.Exists(local) ? local : Path.Combine("/usr/share/doc/halolite", fileName);
        if (!File.Exists(path)) { StatusLine.Text = $"未找到 {fileName}"; return; }
        try { System.Diagnostics.Process.Start("xdg-open", $"\"{path}\""); }
        catch (Exception ex) { StatusLine.Text = $"打开失败：{ex.Message}"; }
    }

    private void RefreshInfo()
    {
        var dev = EngineHost.Engine?.Device;
        DeviceProduct.Text = dev is { IsConnected: true } ? dev.Product : "未连接";
        DevicePath.Text = dev is { IsConnected: true } ? dev.Path : "—";

        try
        {
            var lines = HidrawDevice.Probe().ToList();
            DeviceProbe.Text = lines.Count > 0 ? string.Join("\n", lines) : "未发现花再 hidraw 接口";
        }
        catch (Exception ex) { DeviceProbe.Text = $"枚举失败：{ex.Message}"; }

        var dir = EngineHost.Options.CacheDirectory;
        if (Directory.Exists(dir))
        {
            var files = Directory.EnumerateFiles(dir, "*", SearchOption.AllDirectories).ToList();
            long bytes = files.Sum(f => new FileInfo(f).Length);
            CacheInfo.Text = $"{dir}\n{files.Count} 个文件 · {bytes / 1024.0:F0} KB";
        }
        else
        {
            CacheInfo.Text = $"{dir}\n（尚无缓存）";
        }
    }
}
