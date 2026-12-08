namespace SpotiIsland.Core.Models;

public sealed record PlayerState
{
    public bool Connected { get; init; }
    public string TrackId { get; init; } = string.Empty;
    public string Title { get; init; } = string.Empty;
    public string Artist { get; init; } = string.Empty;
    public string Album { get; init; } = string.Empty;
    public string ArtUrl { get; init; } = string.Empty;
    public bool IsPlaying { get; init; }
    public long PositionMs { get; init; }
    public long DurationMs { get; init; }
    public double Volume { get; init; } = 1.0;
    public bool IsMuted { get; init; }
    public bool IsLiked { get; init; }
    public bool IsShuffle { get; init; }
    /// <summary>
    /// 0 = off, 1 = repeat context, 2 = repeat track
    /// </summary>
    public int RepeatMode { get; init; }
    public long TimestampMs { get; init; }

    public static PlayerState Disconnected { get; } = new()
    {
        Connected = false,
        Volume = 1.0
    };
}
