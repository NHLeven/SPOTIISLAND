using SpotiIsland.Core.Audio;

namespace SpotiIsland.Core.Lyrics;

public sealed class VocalKaraokeTracker
{
    private long _lineStartMs;
    private double _lineSpanMs;
    private double _estSingingMs;
    private int _wordCount = 1;
    private long _lastPositionMs;
    private double _progress;
    private bool _isInitialized;

    public double Progress => _progress;

    public void Reset(
        long lineStartMs,
        long? lineEndMs,
        int wordCount,
        int syllableCount,
        long currentPositionMs)
    {
        var safeSyllables = Math.Max(1, syllableCount);
        var rawGap = (lineEndMs.HasValue && lineEndMs.Value > lineStartMs)
            ? (lineEndMs.Value - lineStartMs)
            : Math.Max(2200L, safeSyllables * 340L);

        _lineStartMs = lineStartMs;
        _lineSpanMs = Math.Clamp(rawGap, 500.0, 14000.0);

        var syllableTargetMs = Math.Max(1400.0, safeSyllables * 320.0);
        _estSingingMs = Math.Clamp(rawGap * 0.90, 500.0, Math.Max(2200.0, syllableTargetMs));
        if (rawGap < _estSingingMs)
        {
            _estSingingMs = Math.Max(450.0, rawGap * 0.94);
        }

        _wordCount = Math.Max(1, wordCount);
        _progress = Math.Clamp((currentPositionMs - lineStartMs) / _estSingingMs, 0.0, 1.0);
        _lastPositionMs = currentPositionMs;
        _isInitialized = true;
    }

    public void Clear()
    {
        _isInitialized = false;
        _progress = 0.0;
        _lastPositionMs = 0;
    }

    public double Update(long positionMs, bool isPlaying, VocalFrameMetrics vocal)
    {
        if (!_isInitialized)
        {
            return 0.0;
        }

        // Detect seek jumps cleanly and snap progress immediately
        if (positionMs < _lastPositionMs - 160 || positionMs > _lastPositionMs + 900)
        {
            _progress = Math.Clamp((positionMs - _lineStartMs) / _estSingingMs, 0.0, 1.0);
            _lastPositionMs = positionMs;
            return _progress;
        }

        var dtMs = Math.Clamp(positionMs - _lastPositionMs, 0L, 250L);
        _lastPositionMs = positionMs;

        if (!isPlaying || dtMs <= 0)
        {
            return _progress;
        }

        var tSing = Math.Clamp((positionMs - _lineStartMs) / _estSingingMs, 0.0, 1.0);
        var tLine = Math.Clamp((positionMs - _lineStartMs) / _lineSpanMs, 0.0, 1.0);

        if (!vocal.HasRecentAudio)
        {
            _progress = Math.Clamp(Math.Max(_progress, tSing), 0.0, 1.0);
            return _progress;
        }

        var baseRate = 1.0 / (_estSingingMs / 1000.0);
        var dtSec = dtMs / 1000.0;

        double rateScale;
        if (vocal.VocalActivity < 0.14)
        {
            rateScale = (_progress < 0.04 && tLine < 0.28) ? 0.05 : 0.14;
        }
        else
        {
            rateScale = 0.72 + (1.25 * vocal.VocalActivity);
        }

        var onsetNudge = (vocal.VocalActivity >= 0.14 && vocal.SyllableOnset > 0.20)
            ? Math.Min(0.18 / _wordCount, (vocal.SyllableOnset - 0.20) * (0.28 / _wordCount))
            : 0.0;

        var next = _progress + (baseRate * rateScale * dtSec) + onsetNudge;

        var maxLead = Math.Min(1.0, (tSing * 1.42) + 0.14);
        var minFloor = 0.0;
        if (tLine >= 0.84)
        {
            minFloor = Math.Clamp((tLine - 0.84) / 0.14, 0.0, 1.0);
        }
        else if (tSing > 0.24)
        {
            minFloor = Math.Max(0.0, tSing - 0.26);
        }

        _progress = Math.Clamp(Math.Max(_progress, Math.Min(next, maxLead)), minFloor, 1.0);
        return _progress;
    }
}
