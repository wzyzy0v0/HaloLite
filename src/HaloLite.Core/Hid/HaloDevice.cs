using HaloLite.Core.Protocol;
using Microsoft.Win32.SafeHandles;

namespace HaloLite.Core.Hid;

/// <summary>
/// 一个打开的 Halo HID 控制通道。句柄常驻复用（不每次重开），所有读写串行化。
/// </summary>
public sealed class HaloDevice : IDisposable
{
    private readonly SafeFileHandle _handle;
    private readonly FileStream _stream;
    private readonly int _outputLength;
    private readonly int _inputLength;
    private readonly SemaphoreSlim _lock = new(1, 1);
    private volatile bool _disposed;

    public string Path { get; }
    public string Product { get; }
    public bool IsConnected => !_disposed;
    /// <summary>缓存检测到的氛围灯区段 ID（A160=0x20, A106=0x13）。</summary>
    internal byte? AmbientZoneId { get; set; }

    /// <summary>读写失败（通常是设备被拔掉）时触发一次。</summary>
    public event EventHandler? Disconnected;

    private HaloDevice(string path, SafeFileHandle handle, string product, int outLen, int inLen)
    {
        Path = path;
        Product = product;
        _handle = handle;
        _outputLength = outLen;
        _inputLength = inLen;
        _stream = new FileStream(handle, FileAccess.ReadWrite, bufferSize: 0, isAsync: true);
    }

    /// <summary>按 VID/PID/接口号/UsagePage 精确匹配并打开第一个 Halo 控制接口。找不到返回 null。</summary>
    public static HaloDevice? TryOpen()
    {
        string mi = $"&mi_{HaloProtocol.InterfaceNumber:d2}";

        foreach (var path in NativeHid.GetHidInterfacePaths())
        {
            var lower = path.ToLowerInvariant();
            if (!IsHaloPath(lower) || !lower.Contains(mi)) continue;

            var handle = NativeHid.CreateFile(path,
                NativeHid.GENERIC_READ | NativeHid.GENERIC_WRITE,
                NativeHid.FILE_SHARE_READ | NativeHid.FILE_SHARE_WRITE,
                0, NativeHid.OPEN_EXISTING, NativeHid.FILE_FLAG_OVERLAPPED, 0);
            if (handle.IsInvalid) { handle.Dispose(); continue; }

            if (!NativeHid.TryGetCaps(handle, out var caps)
                || caps.UsagePage != HaloProtocol.UsagePage
                || caps.Usage != HaloProtocol.Usage
                || caps.OutputReportByteLength == 0)
            {
                handle.Dispose();
                continue;
            }

            var product = NativeHid.GetProductString(handle);
            return new HaloDevice(path, handle, product, caps.OutputReportByteLength, Math.Max((int)caps.InputReportByteLength, HaloProtocol.PacketLength));
        }
        return null;
    }

    private static bool IsHaloPath(string lowerPath)
    {
        foreach (var pid in HaloProtocol.ProductIds)
            if (lowerPath.Contains($"vid_{HaloProtocol.VendorId:x4}&pid_{pid:x4}")) return true;
        return false;
    }

    /// <summary>诊断：列出所有花再 HID 接口及其 Caps（不打开写入）。</summary>
    public static IEnumerable<string> Probe()
    {
        foreach (var path in NativeHid.GetHidInterfacePaths())
        {
            if (!IsHaloPath(path.ToLowerInvariant())) continue;
            using var h = NativeHid.CreateFile(path, 0, NativeHid.FILE_SHARE_READ | NativeHid.FILE_SHARE_WRITE, 0, NativeHid.OPEN_EXISTING, 0, 0);
            if (h.IsInvalid) { yield return $"{path}\n  无法打开"; continue; }
            if (NativeHid.TryGetCaps(h, out var c))
                yield return $"{path}\n  UsagePage=0x{c.UsagePage:X4} Usage=0x{c.Usage:X2} In={c.InputReportByteLength} Out={c.OutputReportByteLength} Feature={c.FeatureReportByteLength} Product={NativeHid.GetProductString(h)}";
            else
                yield return $"{path}\n  GetCaps 失败";
        }
    }

    /// <summary>依次写入报文；灯光命令按协议自动连发 3 次。</summary>
    public async Task SendAsync(params byte[][] packets)
    {
        await _lock.WaitAsync().ConfigureAwait(false);
        try
        {
            foreach (var packet in packets)
            {
                int reps = HaloProtocol.IsAmbientSet(packet) ? HaloProtocol.AmbientRepetitions : 1;
                for (int i = 0; i < reps; i++)
                {
                    await WriteRawAsync(packet).ConfigureAwait(false);
                    if (i + 1 < reps) await Task.Delay(HaloProtocol.AmbientRepeatDelay).ConfigureAwait(false);
                }
            }
        }
        finally { _lock.Release(); }
    }

    /// <summary>发送查询并等待对应命令字的响应帧；超时返回 null。</summary>
    public async Task<byte[]?> QueryAsync(byte[] packet, TimeSpan? timeout = null)
    {
        byte command = packet[3];
        await _lock.WaitAsync().ConfigureAwait(false);
        try
        {
            await WriteRawAsync(packet).ConfigureAwait(false);
            using var cts = new CancellationTokenSource(timeout ?? TimeSpan.FromSeconds(1));
            var buffer = new byte[_inputLength];
            try
            {
                while (true)
                {
                    int n = await _stream.ReadAsync(buffer, cts.Token).ConfigureAwait(false);
                    if (n <= 0) return null;
                    if (HaloProtocol.TryParseResponse(buffer.AsSpan(0, n), command, out _))
                        return buffer[..n];
                    // 其它无关的输入报告，继续读
                }
            }
            catch (OperationCanceledException) { return null; }
        }
        catch (IOException) { OnIoFailure(); throw; }
        finally { _lock.Release(); }
    }

    private async Task WriteRawAsync(byte[] packet)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        byte[] report = packet;
        if (packet.Length != _outputLength)
        {
            report = new byte[_outputLength];
            packet.AsSpan(0, Math.Min(packet.Length, _outputLength)).CopyTo(report);
        }
        try
        {
            await _stream.WriteAsync(report).ConfigureAwait(false);
        }
        catch (IOException)
        {
            OnIoFailure();
            throw;
        }
    }

    private void OnIoFailure()
    {
        if (_disposed) return;
        Dispose();
        Disconnected?.Invoke(this, EventArgs.Empty);
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        _stream.Dispose();
        _handle.Dispose();
    }
}
