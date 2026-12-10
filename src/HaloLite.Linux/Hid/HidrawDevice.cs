using HaloLite.Core.Protocol;

namespace HaloLite.Linux.Hid;

/// <summary>
/// Linux 版 Halo HID 控制通道：通过 /dev/hidrawN 直连。
/// 设备发现走 sysfs（/sys/class/hidraw/*/device/uevent 的 HID_ID + report_descriptor），
/// 匹配 VID/PID + UsagePage 0xFF14 / Usage 0x01，与 Windows 版 HaloDevice 的判定一致。
/// IO 语义与 Windows 版对齐：句柄常驻、串行化、灯光命令自动连发 3 次。
/// </summary>
public sealed class HidrawDevice : IDisposable
{
    private readonly FileStream _stream;
    private readonly int _outputLength;
    private readonly int _inputLength;
    private readonly SemaphoreSlim _lock = new(1, 1);
    private volatile bool _disposed;

    public string Path { get; }
    public string Product { get; }
    public bool IsConnected => !_disposed;

    /// <summary>氛围灯区段 ID（A160=0x20，A106=0x13），首次设置氛围灯时由查询自动探测（与 Windows 版一致）。</summary>
    public byte? AmbientZoneId { get; set; }

    /// <summary>读写失败（通常是设备被拔掉）时触发一次。</summary>
    public event EventHandler? Disconnected;

    private HidrawDevice(string path, string product, int outLen, int inLen)
    {
        Path = path;
        Product = product;
        _outputLength = outLen;
        _inputLength = inLen;
        // 设备文件用同步 IO + 专用线程读，避免 Linux 下 FileStream 异步读设备文件的兼容问题。
        _stream = new FileStream(path, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite, bufferSize: 1, useAsync: false);
    }

    public sealed record Candidate(
        string DevicePath, string SysPath, uint Vid, uint Pid,
        IReadOnlyList<ReportDescriptor.CollectionInfo> Collections,
        ReportDescriptor.Info? Target,
        string? DescriptorError);

    /// <summary>流式读完一个文件（sysfs 属性文件长度不可信，不用 File.ReadAllBytes 的长度路径）。</summary>
    private static byte[] ReadAllBytesRobust(string path)
    {
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        using var ms = new MemoryStream();
        var buf = new byte[4096];
        int n;
        while ((n = fs.Read(buf, 0, buf.Length)) > 0) ms.Write(buf, 0, n);
        return ms.ToArray();
    }

    /// <summary>枚举所有花再 HID 接口（诊断用，不过滤 UsagePage）。</summary>
    public static IEnumerable<Candidate> Enumerate()
    {
        const string root = "/sys/class/hidraw";
        if (!Directory.Exists(root)) yield break;

        foreach (var sysPath in Directory.EnumerateDirectories(root))
        {
            var ueventPath = System.IO.Path.Combine(sysPath, "device", "uevent");
            if (!File.Exists(ueventPath)) continue;

            uint vid = 0, pid = 0;
            foreach (var line in File.ReadLines(ueventPath))
            {
                // HID_ID=0003:00002D99:0000A160  （bus:vid:pid，各 8 位十六进制）
                if (!line.StartsWith("HID_ID=", StringComparison.Ordinal)) continue;
                var parts = line.AsSpan(7).ToString().Split(':');
                if (parts.Length == 3)
                {
                    uint.TryParse(parts[1], System.Globalization.NumberStyles.HexNumber, null, out vid);
                    uint.TryParse(parts[2], System.Globalization.NumberStyles.HexNumber, null, out pid);
                }
            }
            if (vid != HaloProtocol.VendorId) continue;
            if (!HaloProtocol.ProductIds.Contains((ushort)pid)) continue;

            IReadOnlyList<ReportDescriptor.CollectionInfo> collections = [];
            ReportDescriptor.Info? target = null;
            string? descError = null;
            var descPath = System.IO.Path.Combine(sysPath, "device", "report_descriptor");
            try
            {
                var bytes = ReadAllBytesRobust(descPath);
                collections = ReportDescriptor.ParseCollections(bytes);
                target = ReportDescriptor.Parse(bytes, HaloProtocol.UsagePage, HaloProtocol.Usage);
                if (collections.Count == 0) descError = "描述符为空或无法解析";
            }
            catch (Exception ex)
            {
                descError = $"{ex.GetType().Name}: {ex.Message}";
            }

            var name = System.IO.Path.GetFileName(sysPath);
            yield return new Candidate($"/dev/{name}", sysPath, vid, pid, collections, target, descError);
        }
    }

    /// <summary>诊断：列出所有花再 hidraw 接口及其描述符信息。</summary>
    public static IEnumerable<string> Probe()
    {
        foreach (var c in Enumerate())
        {
            if (c.Target is { } t)
            {
                yield return $"{c.DevicePath}  VID={c.Vid:X4} PID={c.Pid:X4}  UsagePage=0x{t.UsagePage:X4} Usage=0x{t.Usage:X2} Out={t.OutputReportBytes}";
            }
            else if (c.Collections.Count > 0)
            {
                var pages = string.Join(", ", c.Collections.Select(x => $"0x{x.UsagePage:X4}"));
                yield return $"{c.DevicePath}  VID={c.Vid:X4} PID={c.Pid:X4}  无 0xFF14 控制接口（Collection: {pages}）";
            }
            else
            {
                yield return $"{c.DevicePath}  VID={c.Vid:X4} PID={c.Pid:X4}  描述符不可读（{c.DescriptorError ?? "未知原因"}）";
            }
        }
    }

    /// <summary>打开第一个匹配 UsagePage/Usage 的 Halo 控制接口。找不到返回 null。</summary>
    public static HidrawDevice? TryOpen()
    {
        var candidates = Enumerate().ToList();

        // 首选：描述符明确含 0xFF14/0x01 控制 Collection 的节点，用其真实输出报告长度。
        foreach (var c in candidates)
        {
            if (c.Target is not { } d || d.OutputReportBytes == 0) continue;
            if (TryOpenCandidate(c, d.OutputReportBytes) is { } dev) return dev;
        }

        // 兜底：描述符读不到/解析不出时，按协议固定 64 字节报告逐个试开
        //（控制 Collection 与厂商 Collection 共用同一 hidraw 节点，靠 Report ID 0x2E 区分，写错节点设备会忽略）。
        foreach (var c in candidates)
        {
            if (c.Target is not null) continue;
            if (TryOpenCandidate(c, HaloProtocol.PacketLength) is { } dev) return dev;
        }

        return null;
    }

    private static HidrawDevice? TryOpenCandidate(Candidate c, int outputLength)
    {
        string product = ReadProductName(c.SysPath);
        try
        {
            return new HidrawDevice(c.DevicePath, product, outputLength, Math.Max(outputLength, HaloProtocol.PacketLength));
        }
        catch (UnauthorizedAccessException)
        {
            // 权限不足（udev 规则未装）时不吞掉，交给上层给出明确提示。
            throw;
        }
        catch (IOException) { /* 该节点打不开，试下一个 */ return null; }
    }

    private static string ReadProductName(string sysPath)
    {
        // 从 hidraw 的 sysfs 路径逐级向上找 USB 设备的 product 文件。
        var dir = new DirectoryInfo(System.IO.Path.Combine(sysPath, "device"));
        for (int i = 0; i < 8 && dir is not null; i++, dir = dir.Parent)
        {
            var f = System.IO.Path.Combine(dir.FullName, "product");
            if (File.Exists(f))
            {
                try { return File.ReadAllText(f).Trim(); } catch { /* 继续向上 */ }
            }
        }
        return "Halo PixelBar";
    }

    /// <summary>依次写入报文；灯光命令按协议自动连发 3 次（与 Windows 版一致）。</summary>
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
                    WriteRaw(packet);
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
            WriteRaw(packet);
            var deadline = DateTime.UtcNow + (timeout ?? TimeSpan.FromSeconds(1));
            var buffer = new byte[_inputLength];
            while (DateTime.UtcNow < deadline)
            {
                var remaining = deadline - DateTime.UtcNow;
                var readTask = Task.Run(() =>
                {
                    try { return _stream.Read(buffer, 0, buffer.Length); }
                    catch { return -1; }
                });
                var done = await Task.WhenAny(readTask, Task.Delay(remaining)).ConfigureAwait(false);
                if (done != readTask) return null; // 超时（被遗弃的读会在下个报告到达时自行结束）
                int n = readTask.Result;
                if (n < 0) { OnIoFailure(); throw new IOException("HID 读取失败"); }
                if (n == 0) continue;
                if (HaloProtocol.TryParseResponse(buffer.AsSpan(0, n), command, out _))
                    return buffer[..n];
                // 其它无关的输入报告，继续读
            }
            return null;
        }
        catch (IOException) { OnIoFailure(); throw; }
        finally { _lock.Release(); }
    }

    private void WriteRaw(byte[] packet)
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
            _stream.Write(report, 0, report.Length);
            _stream.Flush();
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
    }
}
