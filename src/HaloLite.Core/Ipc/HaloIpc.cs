using System.IO.Pipes;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using HaloLite.Core.Protocol;

namespace HaloLite.Core.Ipc;

public sealed record EngineSnapshot(
    string Status,
    bool LyricsPushEnabled,
    bool DeviceConnected,
    string? DeviceProduct,
    string? TrackTitle,
    string? TrackArtist,
    string? TrackAlbum,
    string? TrackAppId,
    string? CurrentText,
    string? LyricsSource,
    string EffectiveColorHex,
    string? AlbumColorHex,
    int OffsetMs,
    string CacheDirectory);

public sealed record IpcRequest(
    string Action,
    bool? BoolVal = null,
    int? IntVal = null,
    int? IntVal2 = null,
    string? StrVal = null,
    string? StrVal2 = null,
    string? StrVal3 = null);

public sealed record IpcResponse(
    bool Ok,
    string? Error = null,
    EngineSnapshot? Snapshot = null,
    int? VolumeMax = null,
    int? VolumeCurrent = null,
    string? ColorHex = null,
    string? Message = null,
    string[]? Sessions = null);

[JsonSerializable(typeof(IpcRequest))]
[JsonSerializable(typeof(IpcResponse))]
[JsonSerializable(typeof(EngineSnapshot))]
public partial class HaloIpcJsonContext : JsonSerializerContext;

/// <summary>轻量命名管道 IPC：按行 JSON，AOT 零反射。</summary>
public static class HaloIpc
{
    public const string PipeName = "HaloLite_IPC_v1";
    public static readonly Encoding Utf8NoBom = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false);

    public static async Task<IpcResponse> SendAsync(IpcRequest request, int timeoutMs = 1500, CancellationToken ct = default)
    {
        try
        {
            await using var client = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut, PipeOptions.Asynchronous);
            await client.ConnectAsync(timeoutMs, ct).ConfigureAwait(false);
            using var writer = new StreamWriter(client, Utf8NoBom, leaveOpen: true) { AutoFlush = true };
            using var reader = new StreamReader(client, Utf8NoBom, detectEncodingFromByteOrderMarks: true, leaveOpen: true);

            var reqJson = JsonSerializer.Serialize(request, HaloIpcJsonContext.Default.IpcRequest);
            await writer.WriteLineAsync(reqJson.AsMemory(), ct).ConfigureAwait(false);
            var respJson = await reader.ReadLineAsync(ct).ConfigureAwait(false);
            if (string.IsNullOrWhiteSpace(respJson))
                return new IpcResponse(false, "空响应");

            return JsonSerializer.Deserialize(respJson.TrimStart('\uFEFF'), HaloIpcJsonContext.Default.IpcResponse)
                ?? new IpcResponse(false, "响应解析失败");
        }
        catch (TimeoutException)
        {
            return new IpcResponse(false, "后台服务未运行");
        }
        catch (Exception ex)
        {
            return new IpcResponse(false, ex.Message);
        }
    }

    public static async Task<bool> IsHostRunningAsync()
    {
        var r = await SendAsync(new IpcRequest("ping"), timeoutMs: 250).ConfigureAwait(false);
        return r.Ok;
    }

    public static EngineSnapshot CreateSnapshot(LyricsEngine engine) => new(
        Status: engine.Status.ToString(),
        LyricsPushEnabled: engine.LyricsPushEnabled,
        DeviceConnected: engine.Device is { IsConnected: true },
        DeviceProduct: engine.Device?.Product,
        TrackTitle: engine.CurrentTrack?.Title,
        TrackArtist: engine.CurrentTrack?.Artist,
        TrackAlbum: engine.CurrentTrack?.Album,
        TrackAppId: engine.CurrentTrack?.AppId,
        CurrentText: engine.CurrentText,
        LyricsSource: engine.LyricsSource,
        EffectiveColorHex: engine.EffectiveTextColor.ToString(),
        AlbumColorHex: engine.CurrentAlbumColor?.ToString(),
        OffsetMs: engine.Options.OffsetMs,
        CacheDirectory: engine.Options.CacheDirectory);
}
