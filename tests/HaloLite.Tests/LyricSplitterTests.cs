using HaloLite.Core.Lyrics;

namespace HaloLite.Tests;

public class LyricSplitterTests
{
    [Fact]
    public void ShortLineIsNotSplit() =>
        Assert.Equal(["我们的歌"], LyricSplitter.Split("我们的歌"));

    [Fact]
    public void LongChineseLineIsSplitEvenly()
    {
        var parts = LyricSplitter.Split("一二三四五六七八九十一二三四五六七八"); // 18 字
        Assert.Equal(2, parts.Count);
        Assert.Equal(9, parts[0].Length);
        Assert.Equal(9, parts[1].Length);
    }

    [Fact]
    public void EnglishWordsAreNotBroken()
    {
        var parts = LyricSplitter.Split("I wanna hold your hand forever and ever");
        Assert.True(parts.Count >= 2);
        Assert.All(parts, p => Assert.True(Core.Protocol.HaloProtocol.FitsScreen(p), p));
        Assert.Equal("I wanna hold your hand forever and ever", string.Join(' ', parts));
    }

    [Fact]
    public void PunctuationStaysWithPreviousChar()
    {
        var parts = LyricSplitter.Split("你好，世界，这是一句很长很长的歌词啊");
        Assert.All(parts, p => Assert.False(p.StartsWith('，'), p));
    }

    [Fact]
    public void SegmentsDistributeLineDuration()
    {
        var segs = LyricSplitter.BuildSegments(
        [
            new LyricLine(1000, "一二三四五六七八九十一二三四五六七八"),
            new LyricLine(5000, "下一句"),
            new LyricLine(8000, ""),
        ]);
        Assert.Equal(4, segs.Count);
        Assert.Equal(1000, segs[0].StartMs);
        Assert.Equal(3000, segs[1].StartMs);
        Assert.Equal("下一句", segs[2].Text);
        Assert.Equal(LyricSplitter.BlankPlaceholder, segs[3].Text);
    }

    [Theory]
    [InlineData(0, -1, 1000)]
    [InlineData(1000, 0, 4000)]
    [InlineData(4999, 0, 1)]
    [InlineData(5000, 1, null)]
    [InlineData(99999, 1, null)]
    public void LocateFindsCurrentSegment(int pos, int expectedIdx, int? expectedNext)
    {
        LyricSegment[] segs = [new(1000, "a"), new(5000, "b")];
        var (idx, next) = LyricSplitter.Locate(segs, pos);
        Assert.Equal(expectedIdx, idx);
        Assert.Equal(expectedNext, next);
    }

    [Fact]
    public void ParsesLrcViaLyricify()
    {
        var lines = Core.Lyrics.LyricsService.ParseLrc("[ti:test]\n[00:01.00]第一句\n[00:03.50]第二句\n");
        Assert.Equal(2, lines.Count);
        Assert.Equal(1000, lines[0].StartMs);
        Assert.Equal("第二句", lines[1].Text);
    }
}
