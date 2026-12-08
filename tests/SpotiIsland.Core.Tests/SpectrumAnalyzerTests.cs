using SpotiIsland.Core.Audio;

namespace SpotiIsland.Core.Tests;

public class SpectrumAnalyzerTests
{
    [Fact]
    public void BandCount_HasSixteenExpandedBands()
    {
        Assert.Equal(16, SpectrumAnalyzer.BandCount);
    }

    [Theory]
    [InlineData(140.0, 1, 3)]
    [InlineData(500.0, 5, 7)]
    [InlineData(1350.0, 8, 10)]
    [InlineData(5000.0, 12, 14)]
    public void FeedSamples_IsolatesSineFrequenciesIntoExpectedSixteenBandRanges(
        double freqHz,
        int minExpectedBand,
        int maxExpectedBand)
    {
        var analyzer = new SpectrumAnalyzer();
        const int sampleRate = 48_000;
        var samples = new float[2048];
        for (var i = 0; i < samples.Length; i++)
        {
            samples[i] = (float)(0.45 * Math.Sin(2.0 * Math.PI * freqHz * i / sampleRate));
        }

        analyzer.FeedSamples(samples, sampleRate);

        Span<double> levels = stackalloc double[SpectrumAnalyzer.BandCount];
        analyzer.CopyBandLevels(levels);

        var maxBand = 0;
        for (var b = 1; b < SpectrumAnalyzer.BandCount; b++)
        {
            if (levels[b] > levels[maxBand])
            {
                maxBand = b;
            }
        }

        Assert.InRange(maxBand, minExpectedBand, maxExpectedBand);
        Assert.True(levels[maxBand] > 0.25, $"Expected peak band {maxBand} to exceed 0.25, got {levels[maxBand]}");
    }

    [Fact]
    public void FeedSamples_AutoGainBoostsLowVolumeAudioAndDecaysOnSilence()
    {
        var analyzer = new SpectrumAnalyzer();
        const int sampleRate = 48_000;
        var quiet = new float[2048];
        for (var i = 0; i < quiet.Length; i++)
        {
            quiet[i] = (float)(0.02 * Math.Sin(2.0 * Math.PI * 1000.0 * i / sampleRate));
        }

        analyzer.FeedSamples(quiet, sampleRate);

        Span<double> levels = stackalloc double[SpectrumAnalyzer.BandCount];
        analyzer.CopyBandLevels(levels);
        Assert.True(levels[8] > 0.15, $"Expected AGC to boost 1000Hz band 8, got {levels[8]}");

        for (var step = 0; step < 30; step++)
        {
            analyzer.DecayTowardSilence(0.75);
        }

        analyzer.CopyBandLevels(levels);
        Assert.All(levels.ToArray(), v => Assert.Equal(0.0, v));
    }
}
