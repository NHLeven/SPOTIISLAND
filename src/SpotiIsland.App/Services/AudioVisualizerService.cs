using System.Buffers.Binary;
using NAudio.Wave;
using SpotiIsland.Core.Audio;

namespace SpotiIsland.App.Services;

public sealed class AudioVisualizerService : IDisposable
{
    private readonly SpectrumAnalyzer _analyzer = new();
    private readonly VocalActivityDetector _vocalDetector = new();
    private readonly object _lifecycleLock = new();

    private WasapiLoopbackCapture? _capture;
    private float[] _monoScratch = new float[2048];
    private float[] _sideScratch = new float[2048];
    private long _lastAudioUtcMs;
    private bool _active;
    private bool _disposed;
    private int _restartScheduled;

    public void SetActive(bool active)
    {
        lock (_lifecycleLock)
        {
            if (_disposed || _active == active)
            {
                return;
            }

            _active = active;
            if (active)
            {
                StartCaptureLocked();
            }
            else
            {
                StopCaptureLocked();
                _analyzer.DecayTowardSilence(0.0);
                _vocalDetector.DecayTowardSilence(0.0);
            }
        }
    }

    public void GetLevels(Span<double> destination, bool isPlaying)
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var lastAudio = Interlocked.Read(ref _lastAudioUtcMs);

        if (!_active || !isPlaying || (now - lastAudio) > 120)
        {
            _analyzer.DecayTowardSilence(0.76);
        }

        _analyzer.CopyBandLevels(destination);
    }

    public VocalFrameMetrics GetVocalMetrics(bool isPlaying)
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var lastAudio = Interlocked.Read(ref _lastAudioUtcMs);
        var hasRecentAudio = _active && isPlaying && (now - lastAudio) <= 180;

        if (!hasRecentAudio)
        {
            _vocalDetector.DecayTowardSilence(0.70);
        }

        return _vocalDetector.GetMetrics(hasRecentAudio);
    }

    private void StartCaptureLocked()
    {
        if (_capture is not null || _disposed)
        {
            return;
        }

        try
        {
            var capture = new WasapiLoopbackCapture();
            capture.DataAvailable += OnDataAvailable;
            capture.RecordingStopped += OnRecordingStopped;
            capture.StartRecording();
            _capture = capture;
        }
        catch
        {
            _capture?.Dispose();
            _capture = null;
            ScheduleRetryIfActive();
        }
    }

    private void StopCaptureLocked()
    {
        var capture = _capture;
        if (capture is null)
        {
            return;
        }

        _capture = null;
        capture.DataAvailable -= OnDataAvailable;
        capture.RecordingStopped -= OnRecordingStopped;
        try
        {
            capture.StopRecording();
        }
        catch
        {
            // Ignore stop exceptions during device switch.
        }
        capture.Dispose();
    }

    private void OnDataAvailable(object? sender, WaveInEventArgs e)
    {
        if (e.BytesRecorded <= 0 || sender is not WasapiLoopbackCapture capture)
        {
            return;
        }

        var format = capture.WaveFormat;
        var channels = Math.Max(1, format.Channels);
        var bytesPerSample = format.BitsPerSample / 8;
        var frameBytes = bytesPerSample * channels;
        if (frameBytes <= 0)
        {
            return;
        }

        var frames = e.BytesRecorded / frameBytes;
        if (frames <= 0)
        {
            return;
        }

        if (_monoScratch.Length < frames)
        {
            _monoScratch = new float[frames];
        }
        if (_sideScratch.Length < frames)
        {
            _sideScratch = new float[frames];
        }

        var isFloat = format.Encoding == WaveFormatEncoding.IeeeFloat ||
                      (format.Encoding == WaveFormatEncoding.Extensible && format.BitsPerSample == 32);

        var buf = e.Buffer.AsSpan(0, frames * frameBytes);
        if (isFloat && bytesPerSample == 4)
        {
            if (channels >= 2)
            {
                for (var f = 0; f < frames; f++)
                {
                    var frameOffset = f * frameBytes;
                    var left = BinaryPrimitives.ReadSingleLittleEndian(buf.Slice(frameOffset, 4));
                    var right = BinaryPrimitives.ReadSingleLittleEndian(buf.Slice(frameOffset + 4, 4));
                    var sum = left + right;
                    for (var ch = 2; ch < channels; ch++)
                    {
                        sum += BinaryPrimitives.ReadSingleLittleEndian(buf.Slice(frameOffset + (ch * 4), 4));
                    }
                    _monoScratch[f] = sum / channels;
                    _sideScratch[f] = (left - right) * 0.5f;
                }
            }
            else
            {
                for (var f = 0; f < frames; f++)
                {
                    _monoScratch[f] = BinaryPrimitives.ReadSingleLittleEndian(buf.Slice(f * frameBytes, 4));
                }
            }
        }
        else if (bytesPerSample == 2)
        {
            if (channels >= 2)
            {
                for (var f = 0; f < frames; f++)
                {
                    var frameOffset = f * frameBytes;
                    var left = BinaryPrimitives.ReadInt16LittleEndian(buf.Slice(frameOffset, 2)) / 32768.0f;
                    var right = BinaryPrimitives.ReadInt16LittleEndian(buf.Slice(frameOffset + 2, 2)) / 32768.0f;
                    var sum = left + right;
                    for (var ch = 2; ch < channels; ch++)
                    {
                        sum += BinaryPrimitives.ReadInt16LittleEndian(buf.Slice(frameOffset + (ch * 2), 2)) / 32768.0f;
                    }
                    _monoScratch[f] = sum / channels;
                    _sideScratch[f] = (left - right) * 0.5f;
                }
            }
            else
            {
                for (var f = 0; f < frames; f++)
                {
                    _monoScratch[f] = BinaryPrimitives.ReadInt16LittleEndian(buf.Slice(f * frameBytes, 2)) / 32768.0f;
                }
            }
        }
        else
        {
            return;
        }

        Interlocked.Exchange(ref _lastAudioUtcMs, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
        var midSpan = _monoScratch.AsSpan(0, frames);
        _analyzer.FeedSamples(midSpan, format.SampleRate);

        if (channels >= 2)
        {
            _vocalDetector.FeedStereoSamples(midSpan, _sideScratch.AsSpan(0, frames), format.SampleRate);
        }
        else
        {
            _vocalDetector.FeedMonoSamples(midSpan, format.SampleRate);
        }
    }

    private void OnRecordingStopped(object? sender, StoppedEventArgs e)
    {
        lock (_lifecycleLock)
        {
            if (ReferenceEquals(sender, _capture))
            {
                StopCaptureLocked();
                if (_active && !_disposed)
                {
                    ScheduleRetryIfActive();
                }
            }
        }
    }

    private void ScheduleRetryIfActive()
    {
        if (Interlocked.Exchange(ref _restartScheduled, 1) != 0)
        {
            return;
        }

        _ = Task.Run(async () =>
        {
            try
            {
                await Task.Delay(1500).ConfigureAwait(false);
                lock (_lifecycleLock)
                {
                    if (_active && !_disposed && _capture is null)
                    {
                        StartCaptureLocked();
                    }
                }
            }
            finally
            {
                Interlocked.Exchange(ref _restartScheduled, 0);
            }
        });
    }

    public void Dispose()
    {
        lock (_lifecycleLock)
        {
            if (_disposed)
            {
                return;
            }
            _disposed = true;
            _active = false;
            StopCaptureLocked();
        }
    }
}
