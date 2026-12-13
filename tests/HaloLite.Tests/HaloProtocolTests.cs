using System.Text;
using HaloLite.Core.Protocol;

namespace HaloLite.Tests;

/// <summary>移植自 halo-pixelbar-mcp/tests/test_halo_core.py，保证字节级一致。</summary>
public class HaloProtocolTests
{
    private static readonly Rgb Pink = new(240, 180, 200);

    [Fact]
    public void AllPacketsAreFixedLength()
    {
        byte[][] packets =
        [
            HaloProtocol.Text("HELLO FROM GPT"),
            HaloProtocol.TextLayout(TextLayout.Center, Pink),
            HaloProtocol.Scene(Scene.Cats, Pink),
            HaloProtocol.ScreenColor(Rgb.Parse("#F0B4C8")),
            HaloProtocol.Ambient(AmbientEffect.Breathing, Rgb.Parse("#F0B4C8"), AmbientBrightness.Medium, 5),
            HaloProtocol.AmbientPower(true),
            HaloProtocol.VolumeQuery(),
            HaloProtocol.VolumeSet(10),
            HaloProtocol.TimeSync(new DateTime(2026, 10, 25, 15, 25, 13)),
        ];
        Assert.All(packets, p => Assert.Equal(HaloProtocol.PacketLength, p.Length));
    }

    [Fact]
    public void TextPacketPreservesUtf8Boundary()
    {
        var packet = HaloProtocol.Text(string.Concat(Enumerable.Repeat("宝宝", 30)));
        int len = packet[7];
        Assert.True(len <= 48);
        var decoded = new UTF8Encoding(false, throwOnInvalidBytes: true).GetString(packet, 8, len);
        Assert.Equal(16, decoded.Length);
    }

    [Fact]
    public void TextPacketHeaderAndChecksum()
    {
        var packet = HaloProtocol.Text("Celia");
        Assert.Equal(new byte[] { 0x2E, 0xAA, 0xED, 0xE8, 0x00, 0x07, 0x00, 0x05 }, packet[..8]);
        Assert.Equal("Celia"u8.ToArray(), packet[8..13]);
        int sum = 0;
        for (int i = 1; i < 13; i++) sum += packet[i];
        Assert.Equal((byte)sum, packet[13]);
    }

    [Fact]
    public void ScreenColorUsesFullOfficialPayload()
    {
        var packet = HaloProtocol.ScreenColor(Rgb.Parse("#22CC88"));
        Assert.Equal(new byte[] { 0x03, 0x22, 0xCC, 0x88, 0, 0, 0xFF, 0xFF, 0xFF }, packet[6..15]);
    }

    [Fact]
    public void RejectsInvalidHexColor() => Assert.False(Rgb.TryParse("pink", out _));

    [Fact]
    public void RejectsOutOfRangeSpeed() =>
        Assert.Throws<ArgumentOutOfRangeException>(() =>
            HaloProtocol.Ambient(AmbientEffect.Breathing, new Rgb(255, 255, 255), AmbientBrightness.Medium, 11));

    [Fact]
    public void AmbientPacketUsesEdifierDeviceType()
    {
        var packet = HaloProtocol.Ambient(AmbientEffect.Breathing, Rgb.Parse("#F0B4C8"), AmbientBrightness.Medium, 4, zoneId: 0x13);
        Assert.Equal(new byte[] { 0x2E, 0xAA, 0xED, 0x6B }, packet[..4]);
        Assert.Equal(new byte[] { 0x13, 0x01, 0xF0, 0xB4, 0xC8, 0x3C, 0x04 }, packet[6..13]);
        Assert.True(HaloProtocol.IsAmbientSet(packet));

        var a160 = HaloProtocol.Ambient(AmbientEffect.Static, Rgb.Parse("#00FF55"), AmbientBrightness.High, 5);
        Assert.Equal(new byte[] { 0x20, 0x03, 0x00, 0xFF, 0x55, 0x64, 0x05 }, a160[6..13]);
    }

    [Fact]
    public void ParsesA160AmbientQueryResponse()
    {
        var raw = Convert.FromHexString("2FBBEC6A002C200301C3B9FF64080201000064080300FF5564FF0400000064FF0502000064FF0600000064FF07000001FFFFD9");
        Assert.True(HaloProtocol.TryParseAmbientInfo(raw, out var zone, out var rgb));
        Assert.Equal(0x20, zone);
        Assert.Equal(new Rgb(0x00, 0xFF, 0x55), rgb);
    }

    [Fact]
    public void VolumePacketsUseOfficialCommands()
    {
        Assert.Equal(new byte[] { 0x2E, 0xAA, 0xED, 0x66, 0x00, 0x00, 0xFD }, HaloProtocol.VolumeQuery()[..7]);
        var packet = HaloProtocol.VolumeSet(10);
        Assert.Equal(new byte[] { 0x2E, 0xAA, 0xED, 0x67, 0x00, 0x01, 0x0A }, packet[..7]);
        int sum = 0;
        for (int i = 1; i < 7; i++) sum += packet[i];
        Assert.Equal((byte)sum, packet[7]);
    }

    [Fact]
    public void RejectsOutOfRangeVolume()
    {
        Assert.Throws<ArgumentOutOfRangeException>(() => HaloProtocol.VolumeSet(-1));
        Assert.Throws<ArgumentOutOfRangeException>(() => HaloProtocol.VolumeSet(17));
    }

    [Fact]
    public void ParsesVolumeResponse()
    {
        byte[] resp = [0x2F, 0xBB, 0xEC, 0x66, 0x00, 0x02, 0x10, 0x0A, 0x1E];
        Assert.True(HaloProtocol.TryParseVolume(resp, out var max, out var cur));
        Assert.Equal(16, max);
        Assert.Equal(10, cur);
    }

    [Fact]
    public void LayoutAndScenePayloadsMatchReference()
    {
        Assert.Equal(new byte[] { 0x01, 240, 180, 200, 0x00, 0x02, 0x01, 0x01, 0xFF },
            HaloProtocol.TextLayout(TextLayout.ScrollRightToLeft, Pink)[6..15]);
        Assert.Equal(new byte[] { 0x02, 240, 180, 200, 0x00, 0x01, 0x04, 0xFF, 0xFF },
            HaloProtocol.Scene(Scene.Cats, Pink)[6..15]);
    }

    [Theory]
    [InlineData("一二三四五六七八九十一二三四五六", true)]
    [InlineData("一二三四五六七八九十一二三四五六七", false)]
    [InlineData("Hello world", true)]
    public void FitsScreen(string text, bool expected) => Assert.Equal(expected, HaloProtocol.FitsScreen(text));

    [Fact]
    public void TimeSyncMatchesOfficialCapture()
    {
        var pkt = HaloProtocol.TimeSync(new DateTime(2026, 10, 25, 15, 25, 13));
        Assert.Equal(new byte[] { 0x2E, 0xAA, 0xED, 0x77, 0x00, 0x09 }, pkt[..6]);
        Assert.Equal(new byte[] { 0x07, 0xEA, 0x0A, 0x19, 0x0F, 0x19, 0x0D, 0x00, 0x01 }, pkt[6..15]);
        int sum = 0;
        for (int i = 1; i < 15; i++) sum += pkt[i];
        Assert.Equal((byte)sum, pkt[15]);

        byte[] ack = [0x2F, 0xBB, 0xEC, 0x77, 0x00, 0x01, 0x01, 0x20];
        Assert.True(HaloProtocol.TryParseTimeSyncAck(ack));
    }
}
