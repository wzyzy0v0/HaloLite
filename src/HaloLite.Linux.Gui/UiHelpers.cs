using Avalonia.Controls;
using Avalonia.Layout;
using Avalonia.Media;
using HaloLite.Core.Protocol;

namespace HaloLite.Linux.Gui;

public static class UiHelpers
{
    /// <summary>预置色板（与默认文字色 #66AFFF 同系，取自 GNOME 调色板）。</summary>
    public static readonly Rgb[] Palette =
    [
        new(0x66, 0xAF, 0xFF), // 亮蓝（默认）
        new(0x35, 0x84, 0xE4), // Adwaita 蓝
        new(0x33, 0xD1, 0x7A), // 绿
        new(0xF6, 0xD3, 0x2D), // 黄
        new(0xFF, 0x78, 0x00), // 橙
        new(0xE0, 0x1B, 0x24), // 红
        new(0x91, 0x41, 0xAC), // 紫
        new(0xFF, 0xFF, 0xFF), // 白
    ];

    /// <summary>生成一排圆形色板按钮。</summary>
    public static StackPanel CreateSwatches(Action<Rgb> onPick)
    {
        var panel = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        foreach (var color in Palette)
        {
            var c = color;
            var btn = new Button
            {
                Classes = { "swatch" },
                Background = new SolidColorBrush(Color.FromRgb(c.R, c.G, c.B)),
            };
            btn.Click += (_, _) => onPick(c);
            panel.Children.Add(btn);
        }
        return panel;
    }

    public static Color ToColor(Rgb c) => Color.FromRgb(c.R, c.G, c.B);

    public static string StatusText(Linux.Engine.LinuxEngineStatus s) => s switch
    {
        Linux.Engine.LinuxEngineStatus.NoDevice => "未连接设备",
        Linux.Engine.LinuxEngineStatus.Idle => "待机",
        Linux.Engine.LinuxEngineStatus.Searching => "正在搜索歌词",
        Linux.Engine.LinuxEngineStatus.Lyrics => "歌词同步中",
        Linux.Engine.LinuxEngineStatus.NoLyrics => "未找到歌词",
        Linux.Engine.LinuxEngineStatus.Paused => "已暂停",
        _ => s.ToString(),
    };
}
