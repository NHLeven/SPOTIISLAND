using SpotiIsland.Core.Audio;
using SpotiIsland.Core.Lyrics;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Tests;

public class VocalSyncTests
{
    [Fact]
    public void VocalActivityDetector_DetectsCenterFormantAndRejectsWideStereoAndBass()
    {
        const int sampleRate = 48_000;
        var detector = new VocalActivityDetector();

        // 1. Center vocal formant (~1000 Hz, L == R => mid > 0, side == 0)
        var mid = new float[2048];
        var side = new float[2048];
        for (var i = 0; i < mid.Length; i++)
        {
            var val = (float)(0.35 * Math.Sin(2.0 * Math.PI * 1000.0 * i / sampleRate));
            mid[i] = val;
            side[i] = 0.0f;
        }
        detector.FeedStereoSamples(mid, side, sampleRate);
        var centerMetrics = detector.GetMetrics(hasRecentAudio: true);
        Assert.True(centerMetrics.VocalActivity > 0.35, $"Expected strong vocal activity, got {centerMetrics.VocalActivity}");
        Assert.True(centerMetrics.VocalRatio > 0.60, $"Expected high vocal ratio, got {centerMetrics.VocalRatio}");

        // 2. Wide out-of-phase stereo (L == -R => mid == 0, side > 0)
        var wideDetector = new VocalActivityDetector();
        for (var i = 0; i < mid.Length; i++)
        {
            mid[i] = 0.0f;
            side[i] = (float)(0.35 * Math.Sin(2.0 * Math.PI * 1000.0 * i / sampleRate));
        }
        wideDetector.FeedStereoSamples(mid, side, sampleRate);
        var wideMetrics = wideDetector.GetMetrics(hasRecentAudio: true);
        Assert.True(wideMetrics.VocalActivity < 0.12, $"Expected wide stereo to stay suppressed, got {wideMetrics.VocalActivity}");

        // 3. Low bass only (80 Hz) should not trigger vocal activity
        var bassDetector = new VocalActivityDetector();
        for (var i = 0; i < mid.Length; i++)
        {
            mid[i] = (float)(0.40 * Math.Sin(2.0 * Math.PI * 80.0 * i / sampleRate));
        }
        bassDetector.FeedMonoSamples(mid, sampleRate);
        var bassMetrics = bassDetector.GetMetrics(hasRecentAudio: true);
        Assert.True(bassMetrics.VocalActivity < 0.12, $"Expected bass-only to stay suppressed, got {bassMetrics.VocalActivity}");
    }

    [Fact]
    public void VocalActivityDetector_DetectsSyllableOnsetAndDecaysToSilence()
    {
        const int sampleRate = 48_000;
        var detector = new VocalActivityDetector();

        var quiet = new float[1024];
        detector.FeedMonoSamples(quiet, sampleRate);
        Assert.Equal(0.0, detector.GetMetrics(true).VocalActivity);

        var onset = new float[1024];
        for (var i = 0; i < onset.Length; i++)
        {
            onset[i] = (float)(
                (0.18 * Math.Sin(2.0 * Math.PI * 450.0 * i / sampleRate)) +
                (0.24 * Math.Sin(2.0 * Math.PI * 1050.0 * i / sampleRate)) +
                (0.14 * Math.Sin(2.0 * Math.PI * 2100.0 * i / sampleRate)));
        }
        detector.FeedMonoSamples(onset, sampleRate);
        var active = detector.GetMetrics(true);
        Assert.True(active.SyllableOnset > 0.15, $"Expected syllable onset spike, got {active.SyllableOnset}");

        detector.DecayTowardSilence(0.0);
        var silenced = detector.GetMetrics(false);
        Assert.Equal(0.0, silenced.VocalActivity);
        Assert.Equal(0.0, silenced.SyllableOnset);
        Assert.Equal(0.0, silenced.VocalRatio);
    }

    [Fact]
    public void VocalKaraokeTracker_HoldsBeforeVoiceAdvancesOnVocalAndSnapsOnSeek()
    {
        var tracker = new VocalKaraokeTracker();
        tracker.Reset(10_000, 14_000, wordCount: 6, syllableCount: 8, currentPositionMs: 10_000);

        // Silent breath at start of line: progresses almost zero
        var silentMetrics = new VocalFrameMetrics(0.02, 0.0, 0.1, HasRecentAudio: true);
        double afterSilence = 0;
        for (long t = 10_050; t <= 10_400; t += 50)
        {
            afterSilence = tracker.Update(t, isPlaying: true, silentMetrics);
        }
        Assert.True(afterSilence < 0.08, $"Expected silence hold near start, got {afterSilence}");

        // Active singing + syllable onset advances strongly
        var singingMetrics = new VocalFrameMetrics(0.75, 0.55, 0.85, HasRecentAudio: true);
        double afterSinging = afterSilence;
        for (long t = 10_450; t <= 11_400; t += 50)
        {
            afterSinging = tracker.Update(t, isPlaying: true, singingMetrics);
        }
        Assert.True(afterSinging > afterSilence + 0.30, $"Expected fast progress while singing, got {afterSinging}");

        // Mid-line breath pause stays monotonic and moves very slowly
        var midPause = tracker.Update(11_450, isPlaying: true, silentMetrics);
        Assert.True(midPause >= afterSinging);
        Assert.True(midPause - afterSinging < 0.03);

        // Reaches 1.0 cleanly at end of line
        var endProgress = afterSinging;
        for (long t = 11_500; t <= 13_980; t += 100)
        {
            endProgress = tracker.Update(t, isPlaying: true, singingMetrics);
        }
        Assert.Equal(1.0, endProgress, 3);

        // Backward seek snaps immediately
        var snappedBack = tracker.Update(10_200, isPlaying: true, silentMetrics);
        Assert.True(snappedBack < 0.25, $"Expected snap back on backward seek, got {snappedBack}");

        // Offline fallback (no WASAPI audio) still progresses steadily
        var fallbackTracker = new VocalKaraokeTracker();
        fallbackTracker.Reset(0, 4000, wordCount: 4, syllableCount: 6, currentPositionMs: 0);
        var offlineMid = fallbackTracker.Update(2000, isPlaying: true, new VocalFrameMetrics(0, 0, 0, HasRecentAudio: false));
        Assert.True(offlineMid > 0.5 && offlineMid < 1.0);
    }

    [Fact]
    public void EstimateSyllableCount_And_LyricsPayloadSyncTypes_WorkAcrossScripts()
    {
        Assert.Equal(4, LyricWordTimingEngine.EstimateSyllableCount("Xin chào các bạn"));
        Assert.Equal(6, LyricWordTimingEngine.EstimateSyllableCount("Beautiful melody"));
        Assert.Equal(4, LyricWordTimingEngine.EstimateSyllableCount("사랑해요"));

        Assert.True(new LyricsPayload("t", "LINE_SYNCED", "Spotify", null, [new LyricLine(100, "a")]).IsSynced);
        Assert.True(new LyricsPayload("t", "SYLLABLE_SYNCED", "Spotify", null, [new LyricLine(100, "a")]).IsSynced);
        Assert.True(new LyricsPayload("t", "WORD_SYNCED", "Spotify", null, [new LyricLine(100, "a")]).IsSynced);
        Assert.False(new LyricsPayload("t", "UNSYNCED", "Spotify", null, [new LyricLine(-1, "a")]).IsSynced);
    }
}
