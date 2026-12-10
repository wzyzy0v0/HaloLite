using System.Runtime.InteropServices;
using HaloLite.Pages;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Graphics;
using WinRT.Interop;

namespace HaloLite;

public sealed partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);

        var icoPath = Path.Combine(AppContext.BaseDirectory, "HaloLite.ico");
        if (File.Exists(icoPath))
        {
            AppWindow.SetIcon(icoPath);
            TitleBarIcon.Source = new BitmapImage(new Uri(icoPath));
        }

        // 按窗口实际 DPI 缩放计算物理像素尺寸（解决高 DPI 屏幕下窗口过窄导致内容裁切）
        var hwnd = WindowNative.GetWindowHandle(this);
        uint dpi = GetDpiForWindow(hwnd);
        double scale = dpi > 0 ? dpi / 96.0 : 1.0;

        int w = (int)Math.Round(900 * scale);
        int h = (int)Math.Round(660 * scale);
        AppWindow.Resize(new SizeInt32(w, h));
        CenterOnScreen();

        NavView.SelectedItem = NavView.MenuItems[0];
    }

    private void CenterOnScreen()
    {
        var area = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary);
        var size = AppWindow.Size;
        int x = area.WorkArea.X + Math.Max(0, (area.WorkArea.Width - size.Width) / 2);
        int y = area.WorkArea.Y + Math.Max(0, (area.WorkArea.Height - size.Height) / 2);
        AppWindow.Move(new PointInt32(x, y));
    }

    private void NavView_SelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        if (args.IsSettingsSelected)
        {
            ContentFrame.Navigate(typeof(SettingsPage));
            return;
        }

        if (args.SelectedItemContainer?.Tag is string tag)
        {
            var pageType = tag switch
            {
                "nowplaying" => typeof(NowPlayingPage),
                "device" => typeof(DevicePage),
                _ => typeof(NowPlayingPage),
            };
            if (ContentFrame.CurrentSourcePageType != pageType)
                ContentFrame.Navigate(pageType);
        }
    }

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(nint hwnd);
}
