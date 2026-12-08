using System.Numerics;

namespace SpotiIsland.Core.Audio;

public readonly record struct VocalFrameMetrics(
    double VocalActivity,
    double SyllableOnset,
    double VocalRatio,
    bool HasRecentAudio);

public sealed class VocalActivityDetector
{
    public const int FftSize = 1024;
    private const int HopSize = 256;

    private readonly float[] _midRing = new float[FftSize];
    private readonly float[] _sideRing = new float[FftSize];
    private readonly float[] _hannWindow = new float[FftSize];
    private readonly Complex[] _midFft = new Complex[FftSize];
    private readonly Complex[] _sideFft = new Complex[FftSize];
    private readonly double[] _prevLogVocal = new double[FftSize / 2];
    private readonly object _sync = new();

    private int _ringWritePos;
    private int _filledCount;
    private int _samplesSinceFft;
    private int _sampleRate = 48_000;

    private double _vocalPeak = 0.008;
    private double _vocalFloor = 0.001;
    private double _fluxAvg = 0.015;
    private double _fluxPeak = 0.04;

    private double _vocalActivity;
    private double _syllableOnset;
    private double _vocalRatio;

    public VocalActivityDetector()
    {
        for (var i = 0; i < FftSize; i++)
        {
            _hannWindow[i] = (float)(0.5 * (1.0 - Math.Cos((2.0 * Math.PI * i) / (FftSize - 1))));
        }
    }

    public void FeedMonoSamples(ReadOnlySpan<float> monoSamples, int sampleRate) =>
        FeedStereoSamples(monoSamples, ReadOnlySpan<float>.Empty, sampleRate);

    public void FeedStereoSamples(
        ReadOnlySpan<float> midSamples,
        ReadOnlySpan<float> sideSamples,
        int sampleRate)
    {
        if (midSamples.IsEmpty || sampleRate <= 0)
        {
            return;
        }

        lock (_sync)
        {
            _sampleRate = sampleRate;
            var hasSideInput = !sideSamples.IsEmpty;

            for (var i = 0; i < midSamples.Length; i++)
            {
                _midRing[_ringWritePos] = midSamples[i];
                _sideRing[_ringWritePos] = (hasSideInput && i < sideSamples.Length) ? sideSamples[i] : 0.0f;
                _ringWritePos = (_ringWritePos + 1) % FftSize;

                if (_filledCount < FftSize)
                {
                    _filledCount++;
                }

                _samplesSinceFft++;
                if (_filledCount >= FftSize && _samplesSinceFft >= HopSize)
                {
                    _samplesSinceFft = 0;
                    ProcessCurrentWindow();
                }
            }

            if (_filledCount >= FftSize && _samplesSinceFft > 0 && midSamples.Length >= FftSize)
            {
                _samplesSinceFft = 0;
                ProcessCurrentWindow();
            }
        }
    }

    public VocalFrameMetrics GetMetrics(bool hasRecentAudio)
    {
        lock (_sync)
        {
            return new VocalFrameMetrics(_vocalActivity, _syllableOnset, _vocalRatio, hasRecentAudio);
        }
    }

    public void DecayTowardSilence(double factor = 0.72)
    {
        var clamped = Math.Clamp(factor, 0.0, 0.99);
        lock (_sync)
        {
            if (clamped == 0.0)
            {
                _vocalActivity = 0.0;
                _syllableOnset = 0.0;
                _vocalRatio = 0.0;
                return;
            }

            _vocalActivity *= clamped;
            _syllableOnset *= clamped * 0.78;
            _vocalRatio *= Math.Max(clamped, 0.80);

            if (_vocalActivity < 0.004) _vocalActivity = 0.0;
            if (_syllableOnset < 0.004) _syllableOnset = 0.0;
            if (_vocalRatio < 0.004) _vocalRatio = 0.0;
        }
    }

    private void ProcessCurrentWindow()
    {
        double midSumSq = 0.0;
        double sideSumSq = 0.0;

        for (var i = 0; i < FftSize; i++)
        {
            var idx = (_ringWritePos + i) % FftSize;
            var m = _midRing[idx];
            var s = _sideRing[idx];
            midSumSq += m * m;
            sideSumSq += s * s;

            var win = _hannWindow[i];
            _midFft[i] = new Complex(m * win, 0.0);
            _sideFft[i] = new Complex(s * win, 0.0);
        }

        var midRms = Math.Sqrt(midSumSq / FftSize);
        if (midRms < 0.0012)
        {
            Array.Clear(_prevLogVocal);
            _vocalActivity *= 0.72;
            _syllableOnset *= 0.65;
            _vocalRatio *= 0.75;
            if (_vocalActivity < 0.004) _vocalActivity = 0.0;
            if (_syllableOnset < 0.004) _syllableOnset = 0.0;
            if (_vocalRatio < 0.004) _vocalRatio = 0.0;
            return;
        }

        ComputeFft(_midFft);
        var sideRms = Math.Sqrt(sideSumSq / FftSize);
        var useSide = sideRms >= 0.0005;
        if (useSide)
        {
            ComputeFft(_sideFft);
        }

        var hzPerBin = (double)_sampleRate / FftSize;
        var halfBins = FftSize / 2;

        double bassSq = 0.0;
        double chestSq = 0.0;
        double formantSq = 0.0;
        double presenceSq = 0.0;
        double sideVocalSq = 0.0;

        double fluxSum = 0.0;
        double fluxMax = 0.0;
        var fluxBins = 0;

        for (var bin = 1; bin < halfBins; bin++)
        {
            var freq = bin * hzPerBin;
            if (freq < 45.0 || freq > 4600.0)
            {
                continue;
            }

            var midMag = _midFft[bin].Magnitude / FftSize;
            var sideMag = useSide ? (_sideFft[bin].Magnitude / FftSize) : 0.0;

            if (freq <= 190.0)
            {
                bassSq += midMag * midMag;
                continue;
            }

            if (freq >= 200.0 && freq < 650.0)
            {
                var centerMag = Math.Max(0.0, midMag - (0.78 * sideMag));
                chestSq += centerMag * centerMag;
            }
            else if (freq >= 650.0 && freq < 2600.0)
            {
                var centerMag = Math.Max(0.0, midMag - (0.85 * sideMag));
                formantSq += centerMag * centerMag;
            }
            else if (freq >= 2600.0 && freq <= 4600.0)
            {
                var centerMag = Math.Max(0.0, midMag - (0.75 * sideMag));
                presenceSq += centerMag * centerMag;
            }

            if (freq >= 250.0 && freq <= 3400.0)
            {
                sideVocalSq += sideMag * sideMag;
            }

            if (freq >= 250.0 && freq <= 4200.0)
            {
                var fluxCenter = Math.Max(0.0, midMag - (0.82 * sideMag));
                var currLog = Math.Log(1.0 + (24.0 * fluxCenter));
                var diff = currLog - _prevLogVocal[bin];
                if (diff > 0.0)
                {
                    fluxSum += diff;
                    if (diff > fluxMax)
                    {
                        fluxMax = diff;
                    }
                }
                _prevLogVocal[bin] = currLog;
                fluxBins++;
            }
        }

        // Parseval band RMS magnitude keeps tonal vocal energy directly comparable to narrow-band bass
        var bassEnergy = Math.Sqrt(bassSq);
        var chestEnergy = Math.Sqrt(chestSq);
        var formantEnergy = Math.Sqrt(formantSq);
        var presenceEnergy = Math.Sqrt(presenceSq);
        var sideVocalEnergy = Math.Sqrt(sideVocalSq);
        var flux = fluxBins > 0 ? (fluxSum / fluxBins) + (fluxMax * 0.04) : 0.0;

        var vocalEnergy = (chestEnergy * 0.24) + (formantEnergy * 0.56) + (presenceEnergy * 0.20);
        var accompaniment = (bassEnergy * 0.55) + (sideVocalEnergy * 0.75) + 0.0004;
        var ratio = Math.Clamp(vocalEnergy / (vocalEnergy + accompaniment), 0.0, 1.0);
        _vocalRatio = ratio;

        var dominanceGate = Math.Clamp((ratio - 0.14) / 0.42, 0.0, 1.0);

        _vocalPeak = Math.Max(vocalEnergy, Math.Max(0.006, _vocalPeak * 0.996));
        if (vocalEnergy < _vocalFloor)
        {
            _vocalFloor = (_vocalFloor * 0.85) + (vocalEnergy * 0.15);
        }
        else
        {
            _vocalFloor = Math.Min(_vocalPeak * 0.35, (_vocalFloor * 0.997) + (vocalEnergy * 0.003));
        }

        var normEnergy = Math.Clamp(
            (vocalEnergy - _vocalFloor) / Math.Max(0.004, _vocalPeak - _vocalFloor),
            0.0,
            1.0);
        var targetActivity = Math.Pow(normEnergy, 0.72) * dominanceGate;
        var alpha = targetActivity > _vocalActivity ? 0.45 : 0.20;
        _vocalActivity = Math.Clamp(_vocalActivity + ((targetActivity - _vocalActivity) * alpha), 0.0, 1.0);

        _fluxAvg = (_fluxAvg * 0.88) + (flux * 0.12);
        _fluxPeak = Math.Max(flux, Math.Max(0.02, _fluxPeak * 0.994));
        var rawOnset = flux > ((_fluxAvg * 1.35) + 0.012)
            ? Math.Clamp((flux - _fluxAvg) / Math.Max(0.025, _fluxPeak), 0.0, 1.0) * dominanceGate
            : 0.0;
        _syllableOnset = rawOnset > _syllableOnset ? rawOnset : (_syllableOnset * 0.84);

        if (_vocalActivity < 0.004) _vocalActivity = 0.0;
        if (_syllableOnset < 0.004) _syllableOnset = 0.0;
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
