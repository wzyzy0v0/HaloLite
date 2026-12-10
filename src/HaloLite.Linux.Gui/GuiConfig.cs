using System.Text.Json;
using HaloLite.Core.Protocol;
using HaloLite.Linux.Engine;

namespace HaloLite.Linux.Gui;

/// <summary>
/// GUI 配置：与 CLI 共用 ~/.config/halolite/config.json，GUI 读写全量字段，CLI 只读它认识的子集。
/// </summary>
public static class GuiConfig
{
    public static string ConfigPath
    {
        get
        {
            var xdg = Environment.GetEnvironmentVariable("XDG_CONFIG_HOME");
            var baseDir = !string.IsNullOrEmpty(xdg) ? xdg : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".config");
            return Path.Combine(baseDir, "halolite", "config.json");
        }
    }

    public sealed class Data
    {
        public LinuxEngineOptions Options { get; } = new();
        public bool PushEnabled { get; set; } = true;
        public Rgb AmbientColor { get; set; } = new(0x66, 0xAF, 0xFF);
    }

    public static Data Load()
    {
        var data = new Data();
        try
        {
            if (!File.Exists(ConfigPath)) return data;
            using var doc = JsonDocument.Parse(File.ReadAllText(ConfigPath));
            var r = doc.RootElement;
            var o = data.Options;

            if (r.TryGetProperty("textColor", out var v) && Rgb.TryParse(v.GetString(), out var c)) o.TextColor = c;
            if (r.TryGetProperty("ambientColor", out v) && Rgb.TryParse(v.GetString(), out var ac)) data.AmbientColor = ac;
            if (r.TryGetProperty("preferredPlayer", out v)) o.PreferredAppId = v.GetString();
            if (r.TryGetProperty("offsetMs", out v) && v.TryGetInt32(out var i)) o.OffsetMs = i;
            if (r.TryGetProperty("syncAmbientWithAlbumColor", out v)) o.SyncAmbientWithAlbumColor = v.GetBoolean();
            if (r.TryGetProperty("syncScreenWithAlbumColor", out v)) o.SyncScreenWithAlbumColor = v.GetBoolean();
            if (r.TryGetProperty("showTitleWhenNoLyrics", out v)) o.ShowTitleWhenNoLyrics = v.GetBoolean();
            if (r.TryGetProperty("pushEnabled", out v)) data.PushEnabled = v.GetBoolean();
            if (r.TryGetProperty("lyricLayout", out v) && Enum.TryParse<TextLayout>(v.GetString(), out var layout)) o.LyricLayout = layout;
            if (r.TryGetProperty("restoreScene", out v) && Enum.TryParse<Scene>(v.GetString(), out var scene)) o.RestoreScene = scene;
            if (r.TryGetProperty("restoreDelaySec", out v))
                o.RestoreSceneDelay = v.ValueKind == JsonValueKind.Null ? null : TimeSpan.FromSeconds(v.GetDouble());
            if (r.TryGetProperty("albumAmbientEffect", out v) && Enum.TryParse<AmbientEffect>(v.GetString(), out var aeff)) o.AlbumAmbientEffect = aeff;
            if (r.TryGetProperty("albumAmbientBrightness", out v) && Enum.TryParse<AmbientBrightness>(v.GetString(), out var abr)) o.AlbumAmbientBrightness = abr;
            if (r.TryGetProperty("albumAmbientSpeed", out v) && v.TryGetInt32(out i)) o.AlbumAmbientSpeed = i;
            if (r.TryGetProperty("ambientEffect", out v) && Enum.TryParse<AmbientEffect>(v.GetString(), out var eff)) o.AmbientEffect = eff;
            if (r.TryGetProperty("ambientBrightness", out v) && Enum.TryParse<AmbientBrightness>(v.GetString(), out var br)) o.AmbientBrightness = br;
            if (r.TryGetProperty("ambientSpeed", out v) && v.TryGetInt32(out i)) o.AmbientSpeed = i;
            if (r.TryGetProperty("ambientEnabled", out v)) o.AmbientEnabled = v.GetBoolean();
        }
        catch { /* 配置损坏时回退默认值 */ }
        return data;
    }

    public static void Save(Data data)
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(ConfigPath)!);
            var o = data.Options;
            var payload = new Dictionary<string, object?>
            {
                ["textColor"] = o.TextColor.ToString(),
                ["ambientColor"] = data.AmbientColor.ToString(),
                ["preferredPlayer"] = o.PreferredAppId,
                ["offsetMs"] = o.OffsetMs,
                ["syncAmbientWithAlbumColor"] = o.SyncAmbientWithAlbumColor,
                ["syncScreenWithAlbumColor"] = o.SyncScreenWithAlbumColor,
                ["showTitleWhenNoLyrics"] = o.ShowTitleWhenNoLyrics,
                ["pushEnabled"] = data.PushEnabled,
                ["lyricLayout"] = o.LyricLayout.ToString(),
                ["restoreScene"] = o.RestoreScene.ToString(),
                ["restoreDelaySec"] = o.RestoreSceneDelay?.TotalSeconds,
                ["albumAmbientEffect"] = o.AlbumAmbientEffect.ToString(),
                ["albumAmbientBrightness"] = o.AlbumAmbientBrightness.ToString(),
                ["albumAmbientSpeed"] = o.AlbumAmbientSpeed,
                ["ambientEffect"] = o.AmbientEffect.ToString(),
                ["ambientBrightness"] = o.AmbientBrightness.ToString(),
                ["ambientSpeed"] = o.AmbientSpeed,
                ["ambientEnabled"] = o.AmbientEnabled,
            };
            File.WriteAllText(ConfigPath, JsonSerializer.Serialize(payload, new JsonSerializerOptions { WriteIndented = true }));
        }
        catch { /* 保存失败不拦界面 */ }
    }
}
