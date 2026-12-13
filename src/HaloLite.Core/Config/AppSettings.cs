using System.Text.Json;
using System.Text.Json.Serialization;
using HaloLite.Core.Protocol;
using Microsoft.Win32;

namespace HaloLite.Core.Config;

public sealed class AppSettings
{
    public string TextColorHex { get; set; } = "#66AFFF";
    public TextLayout LyricLayout { get; set; } = TextLayout.Center;
    public int OffsetMs { get; set; } = 0;
    public bool ShowTitleWhenNoLyrics { get; set; } = true;
    public bool SyncAmbientWithAlbumColor { get; set; } = true;
    public AmbientEffect AlbumAmbientEffect { get; set; } = AmbientEffect.Breathing;
    public AmbientBrightness AlbumAmbientBrightness { get; set; } = AmbientBrightness.Medium;
    public int AlbumAmbientSpeed { get; set; } = 5;
    public bool SyncScreenWithAlbumColor { get; set; } = false;
    public bool AutoRestoreScene { get; set; } = true;
    public int RestoreDelaySeconds { get; set; } = 5;
    public Scene RestoreScene { get; set; } = Scene.Clock;
    public string? PreferredAppId { get; set; }

    public AmbientEffect AmbientEffect { get; set; } = AmbientEffect.Breathing;
    public string AmbientColorHex { get; set; } = "#66AFFF";
    public AmbientBrightness AmbientBrightness { get; set; } = AmbientBrightness.Medium;
    public int AmbientSpeed { get; set; } = 5;
    public bool AmbientEnabled { get; set; } = true;
    public bool AutoSyncTime { get; set; } = true;

    public static readonly string SettingsDir =
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "HaloLite");
    public static readonly string SettingsPath = Path.Combine(SettingsDir, "settings.json");
    private const string RunRegKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string RunValueName = "HaloLite";

    public static AppSettings Load()
    {
        try
        {
            if (File.Exists(SettingsPath))
            {
                var json = File.ReadAllText(SettingsPath);
                return JsonSerializer.Deserialize(json, AppSettingsJsonContext.Default.AppSettings) ?? new();
            }
        }
        catch { }
        return new();
    }

    public void Save()
    {
        try
        {
            Directory.CreateDirectory(SettingsDir);
            var json = JsonSerializer.Serialize(this, AppSettingsJsonContext.Default.AppSettings);
            File.WriteAllText(SettingsPath, json);
        }
        catch { }
    }

    public EngineOptions ToEngineOptions() => new()
    {
        TextColor = Rgb.TryParse(TextColorHex, out var c) ? c : new Rgb(0x66, 0xAF, 0xFF),
        LyricLayout = LyricLayout,
        OffsetMs = OffsetMs,
        ShowTitleWhenNoLyrics = ShowTitleWhenNoLyrics,
        SyncAmbientWithAlbumColor = SyncAmbientWithAlbumColor,
        AlbumAmbientEffect = AlbumAmbientEffect,
        AlbumAmbientBrightness = AlbumAmbientBrightness,
        AlbumAmbientSpeed = Math.Clamp(AlbumAmbientSpeed, 1, 10),
        SyncScreenWithAlbumColor = SyncScreenWithAlbumColor,
        AmbientEffect = AmbientEffect,
        AmbientBrightness = AmbientBrightness,
        AmbientSpeed = Math.Clamp(AmbientSpeed, 1, 10),
        AmbientEnabled = AmbientEnabled,
        RestoreSceneDelay = AutoRestoreScene ? TimeSpan.FromSeconds(Math.Clamp(RestoreDelaySeconds, 1, 300)) : null,
        RestoreScene = RestoreScene,
        PreferredAppId = string.IsNullOrWhiteSpace(PreferredAppId) ? null : PreferredAppId,
    };

    public void ApplyTo(EngineOptions o)
    {
        o.TextColor = Rgb.TryParse(TextColorHex, out var c) ? c : new Rgb(0x66, 0xAF, 0xFF);
        o.LyricLayout = LyricLayout;
        o.OffsetMs = OffsetMs;
        o.ShowTitleWhenNoLyrics = ShowTitleWhenNoLyrics;
        o.SyncAmbientWithAlbumColor = SyncAmbientWithAlbumColor;
        o.AlbumAmbientEffect = AlbumAmbientEffect;
        o.AlbumAmbientBrightness = AlbumAmbientBrightness;
        o.AlbumAmbientSpeed = Math.Clamp(AlbumAmbientSpeed, 1, 10);
        o.SyncScreenWithAlbumColor = SyncScreenWithAlbumColor;
        o.AmbientEffect = AmbientEffect;
        o.AmbientBrightness = AmbientBrightness;
        o.AmbientSpeed = Math.Clamp(AmbientSpeed, 1, 10);
        o.AmbientEnabled = AmbientEnabled;
        o.RestoreSceneDelay = AutoRestoreScene ? TimeSpan.FromSeconds(Math.Clamp(RestoreDelaySeconds, 1, 300)) : null;
        o.RestoreScene = RestoreScene;
        o.PreferredAppId = string.IsNullOrWhiteSpace(PreferredAppId) ? null : PreferredAppId;
    }

    public static bool GetAutoStart()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunRegKey, writable: false);
            return key?.GetValue(RunValueName) is string s && !string.IsNullOrWhiteSpace(s);
        }
        catch { return false; }
    }

    /// <summary>开机自启指向轻量后台 HaloLite.Host.exe（无 WinUI 内存占用）。</summary>
    public static void SetAutoStart(bool enabled)
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunRegKey, writable: true)
                         ?? Registry.CurrentUser.CreateSubKey(RunRegKey);
            if (enabled)
            {
                var dir = AppContext.BaseDirectory;
                var hostExe = Path.Combine(dir, "HaloLite.Host.exe");
                var target = File.Exists(hostExe) ? hostExe : Environment.ProcessPath;
                if (!string.IsNullOrWhiteSpace(target))
                    key.SetValue(RunValueName, $"\"{target}\"");
            }
            else
            {
                key.DeleteValue(RunValueName, throwOnMissingValue: false);
            }
        }
        catch { }
    }
}

[JsonSourceGenerationOptions(WriteIndented = true, Converters = [typeof(JsonStringEnumConverter<TextLayout>), typeof(JsonStringEnumConverter<Scene>), typeof(JsonStringEnumConverter<AmbientEffect>), typeof(JsonStringEnumConverter<AmbientBrightness>)])]
[JsonSerializable(typeof(AppSettings))]
public partial class AppSettingsJsonContext : JsonSerializerContext;
