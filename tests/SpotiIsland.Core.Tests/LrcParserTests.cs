using SpotiIsland.Core.Lyrics;

namespace SpotiIsland.Core.Tests;

public class LrcParserTests
{
    [Fact]
    public void ParseLrc_HandlesMultiTimestampsFractionsMetadataAndEndTimes()
    {
        const string lrc = """
            [ti:Sample Song]
            [ar:Artist Name]
            [al:Album Name]
            [00:05.50]First line
            [00:12.125][01:05.5]Chorus line
            [00:20.00]
            [00:25.00]Second verse
            """;

        var lines = LrcParser.ParseLrc(lrc);

        Assert.Equal(4, lines.Count);

        Assert.Equal(5500, lines[0].StartTimeMs);
        Assert.Equal("First line", lines[0].Text);
        Assert.Equal(12125, lines[0].EndTimeMs);

        Assert.Equal(12125, lines[1].StartTimeMs);
        Assert.Equal("Chorus line", lines[1].Text);
        Assert.Equal(20000, lines[1].EndTimeMs);

        Assert.Equal(25000, lines[2].StartTimeMs);
        Assert.Equal("Second verse", lines[2].Text);
        Assert.Equal(65500, lines[2].EndTimeMs);

        Assert.Equal(65500, lines[3].StartTimeMs);
        Assert.Equal("Chorus line", lines[3].Text);
        Assert.Null(lines[3].EndTimeMs);
    }

    [Fact]
    public void ParseSpotifyColorLyricsJson_ParsesSyncedLinesAndColorHex()
    {
        // -14803426 in signed 32-bit ARGB == 0xFF1E1E1E -> #1E1E1E
        const string json = """
            {
              "colors": {
                "background": -14803426,
                "text": -1
              },
              "lyrics": {
                "syncType": "LINE_SYNCED",
                "lines": [
                  { "startTimeMs": "12000", "words": "Line one" },
                  { "startTimeMs": "18500", "words": "" },
                  { "startTimeMs": "25000", "words": "Line two" }
                ]
              }
            }
            """;

        var payload = LrcParser.ParseSpotifyColorLyricsJson("track123", json);

        Assert.Equal("track123", payload.TrackId);
        Assert.Equal("LINE_SYNCED", payload.SyncType);
        Assert.Equal("Spotify", payload.Provider);
        Assert.Equal("#1E1E1E", payload.AccentHex);
        Assert.True(payload.IsSynced);
        Assert.Equal(2, payload.Lines.Count);
        Assert.Equal(12000, payload.Lines[0].StartTimeMs);
        Assert.Equal(18500, payload.Lines[0].EndTimeMs);
        Assert.Equal("Line one", payload.Lines[0].Text);
        Assert.Equal(25000, payload.Lines[1].StartTimeMs);
        Assert.Equal("Line two", payload.Lines[1].Text);
    }

    [Fact]
    public void ParsePlainLyrics_ProducesUnsyncedLines()
    {
        const string plain = "Line A\r\n\r\n  Line B  \n";
        var lines = LrcParser.ParsePlainLyrics(plain);

        Assert.Equal(2, lines.Count);
        Assert.Equal(-1, lines[0].StartTimeMs);
        Assert.Equal("Line A", lines[0].Text);
        Assert.Equal(-1, lines[1].StartTimeMs);
        Assert.Equal("Line B", lines[1].Text);
    }

    [Fact]
    public void ParseLrc_ParsesEnhancedInlineWordTimestamps()
    {
        const string enhanced = "[00:10.00]<00:10.00>Nơi <00:10.50>này <00:11.00>có anh\n[00:13.00]Next";
        var lines = LrcParser.ParseLrc(enhanced);

        Assert.Equal(2, lines.Count);
        Assert.Equal("Nơi này có anh", lines[0].Text);
        Assert.NotNull(lines[0].Words);
        Assert.Equal(3, lines[0].Words!.Count);
        Assert.Equal(10_000, lines[0].Words![0].StartTimeMs);
        Assert.Equal(10_500, lines[0].Words![1].StartTimeMs);
        Assert.Equal(11_000, lines[0].Words![2].StartTimeMs);
        Assert.Equal(13_000, lines[0].Words![2].EndTimeMs);
    }

    [Fact]
    public void ParseSpotifyColorLyricsJson_ParsesSyllablesIntoWords()
    {
        const string json = """
            {
              "lyrics": {
                "syncType": "LINE_SYNCED",
                "lines": [
                  {
                    "startTimeMs": "5000",
                    "words": "Hello world",
                    "syllables": [
                      { "startTimeMs": "5000", "numChars": 6 },
                      { "startTimeMs": "5400", "numChars": 5 }
                    ]
                  },
                  { "startTimeMs": "6200", "words": "Next line" }
                ]
              }
            }
            """;

        var payload = LrcParser.ParseSpotifyColorLyricsJson("t_syl", json);
        Assert.NotNull(payload.Lines[0].Words);
        Assert.Equal(2, payload.Lines[0].Words!.Count);
        Assert.Equal("Hello ", payload.Lines[0].Words![0].Text);
        Assert.Equal(5000, payload.Lines[0].Words![0].StartTimeMs);
        Assert.Equal(5400, payload.Lines[0].Words![0].EndTimeMs);
        Assert.Equal("world", payload.Lines[0].Words![1].Text);
    }
}
