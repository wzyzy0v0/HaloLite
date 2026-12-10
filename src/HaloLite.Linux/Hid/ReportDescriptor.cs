namespace HaloLite.Linux.Hid;

/// <summary>
/// HID 报告描述符解析（支持多顶层 Collection）。
/// 花再 A160 的控制节点 hidraw 描述符里有多个顶层 Collection：先是 UsagePage 0xFF13 的
/// 厂商接口，最后才是协议用的 0xFF14（Report ID 0x2E、63 字节数据）。必须按 Collection
/// 分别统计输出报告长度，取目标 Collection 的值；早期实现只认第一个 Collection 且把
/// 后续 Collection 的长度算错，已重写。
/// 数据来自 /sys/class/hidraw/hidrawN/device/report_descriptor。
/// </summary>
public static class ReportDescriptor
{
    /// <summary>一个顶层 Collection 的关键信息：其 Usage Page / Usage 与输出报告总字节数（含报告 ID 前缀）。</summary>
    public sealed record CollectionInfo(ushort UsagePage, ushort Usage, int OutputReportBytes);

    public sealed record Info(ushort UsagePage, ushort Usage, int OutputReportBytes);

    /// <summary>解析出全部顶层 Collection（按出现顺序）。</summary>
    public static IReadOnlyList<CollectionInfo> ParseCollections(ReadOnlySpan<byte> desc)
    {
        var result = new List<CollectionInfo>();
        ushort usagePage = 0;
        ushort pendingUsage = 0;      // 自上一个 Main 条目以来出现的第一个 Local Usage
        bool hasPendingUsage = false;
        int reportSize = 0, reportCount = 0;
        byte? currentReportId = null;

        // 当前 Collection 栈帧：进入 Collection 时的 Page/Usage + 各 Report ID 的输出位计数
        var stack = new Stack<(ushort Page, ushort Usage, Dictionary<byte, int> OutBits, byte FirstReportId)>();

        int i = 0;
        while (i < desc.Length)
        {
            byte b = desc[i];
            if (b == 0xFE) // 长条目：FE len tag ...
            {
                if (i + 2 >= desc.Length) break;
                i += 3 + desc[i + 1];
                continue;
            }

            int sizeCode = b & 0x03;
            int size = sizeCode == 3 ? 4 : sizeCode;
            int type = (b >> 2) & 0x03;   // 0=Main 1=Global 2=Local
            int tag = (b >> 4) & 0x0F;
            if (i + 1 + size > desc.Length) break;
            int value = 0;
            for (int k = 0; k < size; k++) value |= desc[i + 1 + k] << (8 * k);

            switch (type)
            {
                case 1: // Global
                    if (tag == 0x0) usagePage = (ushort)value;               // Usage Page
                    else if (tag == 0x7) reportSize = value;                 // Report Size
                    else if (tag == 0x8) currentReportId = (byte)value;      // Report ID
                    else if (tag == 0x9) reportCount = value;                // Report Count
                    break;
                case 2: // Local
                    if (tag == 0x0 && !hasPendingUsage) { pendingUsage = (ushort)value; hasPendingUsage = true; }
                    break;
                case 0: // Main
                    if (tag == 0xA) // Collection
                    {
                        stack.Push((usagePage, hasPendingUsage ? pendingUsage : (ushort)0,
                            new Dictionary<byte, int>(), currentReportId ?? 0));
                    }
                    else if (tag == 0xC) // End Collection
                    {
                        if (stack.Count > 0)
                        {
                            var frame = stack.Pop();
                            if (stack.Count == 0) // 顶层 Collection 结束
                            {
                                int bytes = 0;
                                foreach (var kv in frame.OutBits)
                                {
                                    int b2 = kv.Value / 8 + 1; // +1 为报告 ID 前缀字节
                                    if (b2 > bytes) bytes = b2;
                                }
                                result.Add(new CollectionInfo(frame.Page, frame.Usage, bytes));
                            }
                        }
                    }
                    else if (tag == 0x9) // Output
                    {
                        if (stack.Count > 0)
                        {
                            var frame = stack.Peek();
                            var id = currentReportId ?? frame.FirstReportId;
                            frame.OutBits.TryGetValue(id, out var bits);
                            frame.OutBits[id] = bits + reportSize * reportCount;
                        }
                    }
                    // Main 条目会消耗 Local 状态
                    hasPendingUsage = false;
                    pendingUsage = 0;
                    break;
            }
            i += 1 + size;
        }

        return result;
    }

    /// <summary>取目标 Usage Page / Usage 的 Collection 信息；没有返回 null。</summary>
    public static Info? Parse(ReadOnlySpan<byte> desc, ushort targetPage, ushort targetUsage)
    {
        foreach (var c in ParseCollections(desc))
        {
            if (c.UsagePage == targetPage && c.Usage == targetUsage && c.OutputReportBytes > 0)
                return new Info(c.UsagePage, c.Usage, c.OutputReportBytes);
        }
        return null;
    }

    /// <summary>兼容旧签名：默认目标为花再控制接口（0xFF14 / 0x01），没有则取第一个 Collection。</summary>
    public static Info? Parse(ReadOnlySpan<byte> desc)
    {
        var all = ParseCollections(desc);
        foreach (var c in all)
        {
            if (c.UsagePage == 0xFF14 && c.Usage == 0x01 && c.OutputReportBytes > 0)
                return new Info(c.UsagePage, c.Usage, c.OutputReportBytes);
        }
        return all.Count > 0 ? new Info(all[0].UsagePage, all[0].Usage, all[0].OutputReportBytes) : null;
    }
}
