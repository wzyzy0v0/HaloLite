using Avalonia.Controls;
using Avalonia.Threading;
using HaloLite.Linux.Gui.Pages;

namespace HaloLite.Linux.Gui;

public partial class MainWindow : Window
{
    private readonly UserControl[] _pages;

    public MainWindow()
    {
        InitializeComponent();
        _pages = [new SyncPage(), new LightPage(), new DevicePage()];
        foreach (var page in _pages)
        {
            page.IsVisible = false;
            Pages.Children.Add(page);
        }
        _pages[0].IsVisible = true;

        Nav.SelectionChanged += (_, _) =>
        {
            int i = Math.Clamp(Nav.SelectedIndex, 0, _pages.Length - 1);
            for (int k = 0; k < _pages.Length; k++) _pages[k].IsVisible = k == i;
        };

        EngineHost.Changed += (_, _) => Dispatcher.UIThread.Post(RefreshStatus);
        RefreshStatus();
    }

    private void RefreshStatus()
    {
        if (EngineHost.StartError is { } err)
        {
            SidebarStatus.Text = $"引擎未启动：{err}";
            return;
        }
        var engine = EngineHost.Engine;
        if (engine is null) { SidebarStatus.Text = "正在启动引擎…"; return; }
        var dev = engine.Device;
        SidebarStatus.Text = dev is { IsConnected: true }
            ? $"已连接：{dev.Product}\n{UiHelpers.StatusText(engine.Status)}"
            : $"未连接设备\n{UiHelpers.StatusText(engine.Status)}";
    }
}
