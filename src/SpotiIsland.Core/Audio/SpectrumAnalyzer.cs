using System.Numerics;

namespace SpotiIsland.Core.Audio;

public sealed class SpectrumAnalyzer
{
    public const int FftSize = 1024;
    public const int BandCount = 16;

    private static readonly (double LowHz, double HighHz)[] BandRanges =
    [
        (45.0, 75.0),
        (75.0, 115.0),
        (115.0, 165.0),
        (165.0, 230.0),
        (230.0, 320.0),
        (320.0, 440.0),
        (440.0, 600.0),
        (600.0, 820.0),
        (820.0, 1120.0),
        (1120.0, 1550.0),
        (1550.0, 2150.0),
        (2150.0, 3000.0),
        (3000.0, 4200.0),
        (4200.0, 5800.0),
        (5800.0, 8200.0),
        (8200.0, 12000.0)
    ];

    private readonly float[] _ringBuffer = new float[FftSize];
    private readonly float[] _hannWindow = new float[FftSize];
    private readonly Complex[] _fftBuffer = new Complex[FftSize];
    private readonly double[] _bandLevels = new double[BandCount];
    private readonly object _sync = new();

    private int _ringWritePos;
    private int _filledCount;
    private int _samplesSinceFft;
    private int _sampleRate = 48000;
    private double _runningPeak = 0.04;

    public SpectrumAnalyzer()
    {
        for (var i = 0; i < FftSize; i++)
        {
            _hannWindow[i] = (float)(0.5 * (1.0 - Math.Cos((2.0 * Math.PI * i) / (FftSize - 1))));
        }
    }

    public void FeedSamples(ReadOnlySpan<float> monoSamples, int sampleRate)
    {
        if (monoSamples.IsEmpty || sampleRate <= 0)
        {
            return;
        }

        lock (_sync)
        {
            _sampleRate = sampleRate;
            for (var i = 0; i < monoSamples.Length; i++)
            {
                _ringBuffer[_ringWritePos] = monoSamples[i];
                _ringWritePos = (_ringWritePos + 1) % FftSize;
                if (_filledCount < FftSize)
                {
                    _filledCount++;
                }

                _samplesSinceFft++;
                if (_filledCount >= FftSize && _samplesSinceFft >= 256)
                {
                    _samplesSinceFft = 0;
                    ProcessCurrentWindow();
                }
            }

            if (_filledCount >= FftSize && _samplesSinceFft > 0 && monoSamples.Length >= FftSize)
            {
                _samplesSinceFft = 0;
                ProcessCurrentWindow();
            }
        }
    }

    public void CopyBandLevels(Span<double> destination)
    {
        if (destination.Length < BandCount)
        {
            throw new ArgumentException($"Destination must have length >= {BandCount}.", nameof(destination));
        }

        lock (_sync)
        {
            for (var i = 0; i < BandCount; i++)
            {
                destination[i] = _bandLevels[i];
            }
        }
    }

    public void DecayTowardSilence(double factor = 0.78)
    {
        var clamped = Math.Clamp(factor, 0.0, 0.99);
        lock (_sync)
        {
            for (var i = 0; i < BandCount; i++)
            {
                _bandLevels[i] *= clamped;
                if (_bandLevels[i] < 0.005)
                {
                    _bandLevels[i] = 0.0;
                }
            }
        }
    }

    private void ProcessCurrentWindow()
    {
        double sumSquares = 0.0;
        for (var i = 0; i < FftSize; i++)
        {
            var idx = (_ringWritePos + i) % FftSize;
            var sample = _ringBuffer[idx];
            sumSquares += sample * sample;
            _fftBuffer[i] = new Complex(sample * _hannWindow[i], 0.0);
        }

        var rms = Math.Sqrt(sumSquares / FftSize);
        if (rms < 0.0012)
        {
            for (var b = 0; b < BandCount; b++)
            {
                _bandLevels[b] *= 0.78;
                if (_bandLevels[b] < 0.005)
                {
                    _bandLevels[b] = 0.0;
                }
            }
            return;
        }

        ComputeFft(_fftBuffer);

        var hzPerBin = (double)_sampleRate / FftSize;
        var halfBins = FftSize / 2;
        Span<double> rawBands = stackalloc double[BandCount];
        Span<double> smoothedSpatial = stackalloc double[BandCount];
        var framePeak = 0.0;

        for (var b = 0; b < BandCount; b++)
        {
            var (lowHz, highHz) = BandRanges[b];
            var startBin = Math.Max(1, (int)Math.Floor(lowHz / hzPerBin));
            var endBin = Math.Min(halfBins - 1, (int)Math.Ceiling(highHz / hzPerBin));
            if (endBin < startBin)
            {
                endBin = startBin;
            }

            var sumMag = 0.0;
            var maxMag = 0.0;
            var count = 0;

            for (var bin = startBin; bin <= endBin; bin++)
            {
                var mag = _fftBuffer[bin].Magnitude / FftSize;
                sumMag += mag;
                if (mag > maxMag)
                {
                    maxMag = mag;
                }
                count++;
            }

            var avgMag = count > 0 ? sumMag / count : 0.0;
            // Slight treble lift (+0.03*b) balances natural 1/f music spectrum across 16 bars
            var tilt = 1.0 + (b * 0.035);
            var energy = ((maxMag * 0.65) + (avgMag * 0.35)) * tilt;
            rawBands[b] = energy;
            if (energy > framePeak)
            {
                framePeak = energy;
            }
        }

        _runningPeak = Math.Max(framePeak, Math.Max(0.025, _runningPeak * 0.992));

        for (var b = 0; b < BandCount; b++)
        {
            var prev = b > 0 ? rawBands[b - 1] : rawBands[b];
            var next = b < BandCount - 1 ? rawBands[b + 1] : rawBands[b];
            var blended = (prev * 0.18) + (rawBands[b] * 0.64) + (next * 0.18);
            var normalized = Math.Clamp(blended / _runningPeak, 0.0, 1.0);
            smoothedSpatial[b] = Math.Pow(normalized, 0.68);
        }

        for (var b = 0; b < BandCount; b++)
        {
            var target = smoothedSpatial[b];
            var alpha = target > _bandLevels[b] ? 0.64 : 0.22;
            _bandLevels[b] += (target - _bandLevels[b]) * alpha;
        }
    }

    private static void ComputeFft(Complex[] buffer)
    {
        var n = buffer.Length;
        var j = 0;
        for (var i = 1; i < n; i++)
        {
            var bit = n >> 1;
            while ((j & bit) != 0)
            {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;

            if (i < j)
            {
                (buffer[i], buffer[j]) = (buffer[j], buffer[i]);
            }
        }

        for (var len = 2; len <= n; len <<= 1)
        {
            var angle = -2.0 * Math.PI / len;
            var wLen = new Complex(Math.Cos(angle), Math.Sin(angle));
            var half = len >> 1;

            for (var i = 0; i < n; i += len)
            {
                var w = Complex.One;
                for (var k = 0; k < half; k++)
                {
                    var u = buffer[i + k];
                    var v = buffer[i + k + half] * w;
                    buffer[i + k] = u + v;
                    buffer[i + k + half] = u - v;
                    w *= wLen;
                }
            }
        }
    }
}
