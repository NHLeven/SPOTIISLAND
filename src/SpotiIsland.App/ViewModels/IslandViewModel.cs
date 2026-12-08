using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Net.Http;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using SpotiIsland.App.Services;
using SpotiIsland.Core.Lyrics;
using SpotiIsland.Core.Models;
using SpotiIsland.Core.Protocol;
using SpotiIsland.Core.Server;

namespace SpotiIsland.App.ViewModels;

public sealed class LyricLineViewModel : INotifyPropertyChanged
{
    private readonly LyricLine _sourceLine;
    private bool _isActive;
    private bool _isPast;
    private string? _translatedText;
    private IReadOnlyList<LyricWord> _translatedWords = Array.Empty<LyricWord>();

    public LyricLineViewModel(LyricLine line)
    {
        _sourceLine = line;
        StartTimeMs = line.StartTimeMs;
        EndTimeMs = line.EndTimeMs;
        Text = line.Text;
        IsSynced = line.StartTimeMs >= 0;
        HasExplicitWordTimings = line.Words is { Count: > 0 };
        EstimatedSyllableCount = IsSynced ? LyricWordTimingEngine.EstimateSyllableCount(line.Text) : 0;
        FormattedTime = IsSynced ? FormatTime(line.StartTimeMs) : string.Empty;
        Words = IsSynced ? LyricWordTimingEngine.BuildWordTimings(line) : Array.Empty<LyricWord>();
    }

    public long StartTimeMs { get; }
    public long? EndTimeMs { get; }
    public string Text { get; }
    public bool IsSynced { get; }
    public bool HasExplicitWordTimings { get; }
    public int EstimatedSyllableCount { get; }
    public string FormattedTime { get; }
    public IReadOnlyList<LyricWord> Words { get; }

    public string? TranslatedText
    {
        get => _translatedText;
        private set
        {
            if (!string.Equals(_translatedText, value, StringComparison.Ordinal))
            {
                _translatedText = value;
                OnPropertyChanged();
                OnPropertyChanged(nameof(HasTranslation));
            }
        }
    }

    public IReadOnlyList<LyricWord> TranslatedWords
    {
        get => _translatedWords;
        private set
        {
            if (!ReferenceEquals(_translatedWords, value))
            {
                _translatedWords = value;
                OnPropertyChanged();
            }
        }
    }

    public bool HasTranslation => !string.IsNullOrWhiteSpace(_translatedText);

    public bool IsActive
    {
        get => _isActive;
        set
        {
            if (_isActive != value)
            {
                _isActive = value;
                OnPropertyChanged();
            }
        }
    }

    public bool IsPast
    {
        get => _isPast;
        set
        {
            if (_isPast != value)
            {
                _isPast = value;
                OnPropertyChanged();
            }
        }
    }

    public void SetTranslation(string? translated)
    {
        if (string.IsNullOrWhiteSpace(translated))
        {
            TranslatedWords = Array.Empty<LyricWord>();
            TranslatedText = null;
            return;
        }

        var clean = translated.Trim();
        var timedWords = IsSynced
            ? LyricWordTimingEngine.BuildWordTimings(new LyricLine(_sourceLine.StartTimeMs, clean, _sourceLine.EndTimeMs))
            : Array.Empty<LyricWord>();

        TranslatedWords = timedWords;
        TranslatedText = clean;
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    private void OnPropertyChanged([CallerMemberName] string? propertyName = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));

    private static string FormatTime(long ms)
    {
        var totalSeconds = Math.Max(0, ms) / 1000;
        return $"{totalSeconds / 60}:{totalSeconds % 60:D2}";
    }
}

public sealed class IslandViewModel : INotifyPropertyChanged, IAsyncDisposable
{
    private static readonly Color DefaultAccentColor = Color.FromRgb(0x1D, 0xB9, 0x54);

    private readonly Dispatcher _dispatcher;
    private readonly SpicetifyBridgeServer _server;
    private readonly LrclibClient _lrclibClient;
    private readonly LyricTranslatorClient _translatorClient;
    private readonly SettingsService _settingsService;
    private readonly StartupRegistryService _startupService;
    private readonly AudioVisualizerService _audioVisualizer;
    private readonly HttpClient _artHttpClient = new() { Timeout = TimeSpan.FromSeconds(6) };
    private readonly Dictionary<string, BitmapImage> _artCache = new(StringComparer.Ordinal);
    private readonly DispatcherTimer _syncTimer;
    private readonly DispatcherTimer _manualScrollResumeTimer;
    private readonly DispatcherTimer _lyricsFallbackTimer;
    private readonly VocalKaraokeTracker _vocalTracker = new();

    private AppSettings _settings;
    private PlayerState _playerState = PlayerState.Disconnected;
    private LyricsPayload _lyricsPayload = LyricsPayload.Empty(string.Empty);
    private CancellationTokenSource? _artCts;
    private CancellationTokenSource? _lrclibCts;
    private CancellationTokenSource? _translateCts;

    private bool _isExpanded;
    private bool _isTranslating;
    private bool _isManualScrolling;
    private bool _isUserSeeking;
    private bool _isRepairingBridge;
    private long _disconnectedSinceUtcMs;
    private long _lastBridgeHealthCheckUtcMs;
    private long _optimisticSeekTargetMs;
    private long _optimisticSeekSetAtUtcMs;
    private long _optimisticSeekUntilUtcMs;
    private long _optimisticVolumeUntilUtcMs;
    private long _lastVolumeSentUtcMs;

    private double _displayPositionMs;
    private long _currentPositionMs;
    private double _activeLineProgress;
    private double _volume = 1.0;
    private int _activeLineIndex = -1;
    private string _lyricsStatusText = "Hãy mở Spotify Desktop (đã cài Spicetify bridge)";
    private ImageSource? _albumArt;
    private Color _accentColor = DefaultAccentColor;
    private SolidColorBrush _accentBrush = new(DefaultAccentColor);
    private Color _lastBackdropSample = Color.FromRgb(16, 18, 26);
    private Brush _islandGlassBackgroundBrush = CreateGlassBackgroundBrush(Color.FromRgb(16, 18, 26), DefaultAccentColor);
    private Brush _islandGlassBorderBrush = CreateGlassBorderBrush(Color.FromRgb(16, 18, 26));

    public IslandViewModel(
        SettingsService settingsService,
        StartupRegistryService startupService)
    {
        _dispatcher = Application.Current.Dispatcher;
        _settingsService = settingsService;
        _startupService = startupService;
        _settings = _settingsService.Load();

        _server = new SpicetifyBridgeServer(_settings.Port > 0 ? _settings.Port : 29741);
        _lrclibClient = new LrclibClient();
        _translatorClient = new LyricTranslatorClient();
        _audioVisualizer = new AudioVisualizerService();

        _server.ConnectionChanged += OnServerConnectionChanged;
        _server.StateReceived += OnServerStateReceived;
        _server.LyricsReceived += OnServerLyricsReceived;

        _syncTimer = new DispatcherTimer(DispatcherPriority.Render, _dispatcher)
        {
            Interval = TimeSpan.FromMilliseconds(150)
        };
        _syncTimer.Tick += OnSyncTick;

        _manualScrollResumeTimer = new DispatcherTimer(DispatcherPriority.Normal, _dispatcher)
        {
            Interval = TimeSpan.FromSeconds(8)
        };
        _manualScrollResumeTimer.Tick += (_, _) =>
        {
            _manualScrollResumeTimer.Stop();
            ResumeAutoScroll();
        };

        _lyricsFallbackTimer = new DispatcherTimer(DispatcherPriority.Normal, _dispatcher)
        {
            Interval = TimeSpan.FromMilliseconds(1800)
        };
        _lyricsFallbackTimer.Tick += (_, _) =>
        {
            _lyricsFallbackTimer.Stop();
            if (!_lyricsPayload.HasLyrics && !string.IsNullOrWhiteSpace(_playerState.TrackId))
            {
                _ = FetchLrclibFallbackAsync(_playerState);
            }
        };
    }

    public ObservableCollection<LyricLineViewModel> LyricsLines { get; } = new();

    public event PropertyChangedEventHandler? PropertyChanged;
    public event Action<int>? ActiveLineChanged;
    public event Action? TrayMetadataChanged;
    public event Action<bool>? TranslationModeChanged;

    public AppSettings Settings => _settings;

    public bool IsConnected => _playerState.Connected;
    public bool HasTrack => _playerState.Connected && !string.IsNullOrWhiteSpace(_playerState.TrackId);
    public bool IsPlaying => _playerState.IsPlaying;
    public string Title => HasTrack
        ? _playerState.Title
        : (IsConnected ? "Chưa có bài hát đang phát" : "Đang chờ Spotify...");
    public string Artist => HasTrack
        ? _playerState.Artist
        : (IsConnected ? "Mở một bài hát trong Spotify" : "Kết nối qua Spicetify Bridge");

    public double DurationMs => Math.Max(1, _playerState.DurationMs);

    public double DisplayPositionMs
    {
        get => _displayPositionMs;
        private set
        {
            if (Math.Abs(_displayPositionMs - value) > 0.5)
            {
                _displayPositionMs = value;
                OnPropertyChanged();
            }
            CurrentPositionMs = (long)Math.Round(value);
        }
    }

    public long CurrentPositionMs
    {
        get => _currentPositionMs;
        private set
        {
            if (_currentPositionMs != value)
            {
                _currentPositionMs = value;
                OnPropertyChanged();
            }
        }
    }

    public double ActiveLineProgress
    {
        get => _activeLineProgress;
        private set
        {
            if (Math.Abs(_activeLineProgress - value) > 0.0005 ||
                (value is 0.0 or 1.0 && _activeLineProgress != value))
            {
                _activeLineProgress = value;
                OnPropertyChanged();
            }
        }
    }

    public double Volume
    {
        get => _volume;
        private set
        {
            if (Math.Abs(_volume - value) > 0.001)
            {
                _volume = value;
                OnPropertyChanged();
            }
        }
    }

    public bool IsMuted => _playerState.IsMuted;
    public bool IsLiked => _playerState.IsLiked;
    public bool IsShuffle => _playerState.IsShuffle;
    public int RepeatMode => _playerState.RepeatMode;

    public bool IsExpanded
    {
        get => _isExpanded;
        set
        {
            if (_isExpanded != value)
            {
                _isExpanded = value;
                OnPropertyChanged();
                UpdateSyncTimerInterval();
                if (_isExpanded && !_isManualScrolling && _activeLineIndex >= 0)
                {
                    ActiveLineChanged?.Invoke(_activeLineIndex);
                }
            }
        }
    }

    public bool IsTranslationEnabled
    {
        get => _settings.TranslateLyrics;
        set
        {
            if (_settings.TranslateLyrics != value)
            {
                _settings.TranslateLyrics = value;
                _settingsService.Save(_settings);
                OnPropertyChanged();
                TranslationModeChanged?.Invoke(value);

                if (value && LyricsLines.Count > 0)
                {
                    _ = TranslateActiveLyricsAsync();
                }
                else
                {
                    _translateCts?.Cancel();
                    IsTranslating = false;
                }

                if (_isExpanded && !_isManualScrolling && _activeLineIndex >= 0)
                {
                    ActiveLineChanged?.Invoke(_activeLineIndex);
                }
            }
        }
    }

    public bool IsTranslating
    {
        get => _isTranslating;
        private set
        {
            if (_isTranslating != value)
            {
                _isTranslating = value;
                OnPropertyChanged();
            }
        }
    }

    public bool IsManualScrolling
    {
        get => _isManualScrolling;
        private set
        {
            if (_isManualScrolling != value)
            {
                _isManualScrolling = value;
                OnPropertyChanged();
            }
        }
    }

    public bool HasLyrics => LyricsLines.Count > 0;
    public bool IsSyncedLyrics => _lyricsPayload.IsSynced;
    public string ProviderLabel => _lyricsPayload.HasLyrics ? _lyricsPayload.Provider : string.Empty;
    public int ActiveLineIndex => _activeLineIndex;

    public string LyricsStatusText
    {
        get => _lyricsStatusText;
        private set
        {
            if (!string.Equals(_lyricsStatusText, value, StringComparison.Ordinal))
            {
                _lyricsStatusText = value;
                OnPropertyChanged();
            }
        }
    }

    public ImageSource? AlbumArt
    {
        get => _albumArt;
        private set
        {
            if (!ReferenceEquals(_albumArt, value))
            {
                _albumArt = value;
                OnPropertyChanged();
            }
        }
    }

    public Color AccentColor
    {
        get => _accentColor;
        private set
        {
            if (_accentColor != value)
            {
                _accentColor = value;
                AccentBrush = new SolidColorBrush(value);
                RebuildGlassBrushes(_lastBackdropSample, force: true);
                OnPropertyChanged();
            }
        }
    }

    public SolidColorBrush AccentBrush
    {
        get => _accentBrush;
        private set
        {
            _accentBrush = value;
            OnPropertyChanged();
        }
    }

    public Brush IslandGlassBackgroundBrush
    {
        get => _islandGlassBackgroundBrush;
        private set
        {
            _islandGlassBackgroundBrush = value;
            OnPropertyChanged();
        }
    }

    public Brush IslandGlassBorderBrush
    {
        get => _islandGlassBorderBrush;
        private set
        {
            _islandGlassBorderBrush = value;
            OnPropertyChanged();
        }
    }

    public bool HideWhenSpotifyVisible
    {
        get => _settings.HideWhenSpotifyVisible;
        set
        {
            if (_settings.HideWhenSpotifyVisible != value)
            {
                _settings.HideWhenSpotifyVisible = value;
                _settingsService.Save(_settings);
                OnPropertyChanged();
            }
        }
    }

    public bool HideInFullscreen
    {
        get => _settings.HideInFullscreen;
        set
        {
            if (_settings.HideInFullscreen != value)
            {
                _settings.HideInFullscreen = value;
                _settingsService.Save(_settings);
                OnPropertyChanged();
            }
        }
    }

    public bool AutoCollapseOnDeactivate
    {
        get => _settings.AutoCollapseOnDeactivate;
        set
        {
            if (_settings.AutoCollapseOnDeactivate != value)
            {
                _settings.AutoCollapseOnDeactivate = value;
                _settingsService.Save(_settings);
                OnPropertyChanged();
            }
        }
    }

    public bool IsStartupEnabled => _startupService.IsEnabled();

    public void Start()
    {
        _startupService.RefreshPathIfEnabled();
        _disconnectedSinceUtcMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        _lastBridgeHealthCheckUtcMs = 0;
        _server.Start();
        _syncTimer.Start();
        _audioVisualizer.SetActive(true);
    }

    public void CheckBridgeHealth()
    {
        if (IsConnected || _isRepairingBridge || _disconnectedSinceUtcMs <= 0)
        {
            return;
        }

        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        if (now - _disconnectedSinceUtcMs < 8000 || now - _lastBridgeHealthCheckUtcMs < 5000)
        {
            return;
        }

        _lastBridgeHealthCheckUtcMs = now;
        if (SpotiIsland.App.Native.SpicetifyRepairService.IsSpotifyProcessRunning())
        {
            LyricsStatusText = SpotiIsland.App.Native.SpicetifyRepairService.IsSpicetifyInstalled()
                ? "Spotify đang chạy nhưng chưa đồng bộ (chưa cài bridge hoặc Spotify vừa cập nhật). Chuột phải → Cài / Sửa kết nối Spotify."
                : "Spotify đang chạy nhưng máy chưa cài Spicetify CLI. Chuột phải → Cài / Sửa kết nối Spotify.";
        }
    }

    public async Task RepairSpicetifyBridgeAsync()
    {
        if (_isRepairingBridge)
        {
            return;
        }

        _isRepairingBridge = true;
        await _dispatcher.InvokeAsync(() =>
            LyricsStatusText = "Đang cài / kích hoạt Spicetify Bridge...");

        try
        {
            var result = await SpotiIsland.App.Native.SpicetifyRepairService.RepairBridgeAsync()
                .ConfigureAwait(false);
            await _dispatcher.InvokeAsync(() =>
            {
                LyricsStatusText = result.Message;
                if (result.Success)
                {
                    _disconnectedSinceUtcMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                    return;
                }

                if (result.MissingSpicetifyCli)
                {
                    var answer = MessageBox.Show(
                        "Máy của bạn chưa có Spicetify CLI để Spotify kết nối với SpotiIsland.\n\nBạn có muốn mở PowerShell để tự động cài Spicetify CLI ngay bây giờ không?",
                        "SpotiIsland — Thiếu Spicetify CLI",
                        MessageBoxButton.YesNo,
                        MessageBoxImage.Information);

                    if (answer == MessageBoxResult.Yes)
                    {
                        LyricsStatusText = SpotiIsland.App.Native.SpicetifyRepairService.LaunchSpicetifyInstallerTerminal()
                            ? "Đang mở PowerShell cài Spicetify CLI. Cài xong hãy bấm Cài / Sửa kết nối Spotify lại."
                            : "Không thể tự mở PowerShell. Hãy cài Spicetify CLI thủ công rồi bấm Cài / Sửa kết nối lại.";
                    }
                }
            });
        }
        finally
        {
            await _dispatcher.InvokeAsync(() => _isRepairingBridge = false);
        }
    }

    public void SetVisualizerActive(bool active) => _audioVisualizer.SetActive(active);

    public void SampleAudioLevels(Span<double> destination) =>
        _audioVisualizer.GetLevels(destination, _playerState.IsPlaying);

    public void UpdateBackdropColor(Color sampledColor) => RebuildGlassBrushes(sampledColor, force: false);

    public void ToggleStartup()
    {
        _startupService.SetEnabled(!_startupService.IsEnabled());
        OnPropertyChanged(nameof(IsStartupEnabled));
    }

    public void SavePosition(double left, double top)
    {
        _settings.WindowLeft = left;
        _settings.WindowTop = top;
        _settings.HasCustomPosition = true;
        _settingsService.Save(_settings);
    }

    public void ClearCustomPosition()
    {
        _settings.HasCustomPosition = false;
        _settingsService.Save(_settings);
    }

    public void BeginSeek() => _isUserSeeking = true;

    public void UpdateSeekPreview(double positionMs)
    {
        DisplayPositionMs = Math.Clamp(positionMs, 0, DurationMs);
        UpdateActiveLineIndex((long)DisplayPositionMs);
    }

    public async Task CommitSeekAsync(double positionMs)
    {
        var clamped = (long)Math.Clamp(Math.Round(positionMs), 0, DurationMs);
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

        _isUserSeeking = false;
        _optimisticSeekTargetMs = clamped;
        _optimisticSeekSetAtUtcMs = now;
        _optimisticSeekUntilUtcMs = now + 700;
        _playerState = _playerState with
        {
            PositionMs = clamped,
            TimestampMs = now
        };
        DisplayPositionMs = clamped;
        UpdateActiveLineIndex(clamped, forceNotify: true);

        try
        {
            await _server.SendCommandAsync(BridgeProtocol.CreateSeekCommand(clamped)).ConfigureAwait(false);
        }
        catch
        {
            // Ignore transient bridge disconnect during seek.
        }
    }

    public async Task SeekToLyricLineAsync(LyricLineViewModel line)
    {
        if (!line.IsSynced)
        {
            return;
        }

        IsManualScrolling = false;
        _manualScrollResumeTimer.Stop();
        await CommitSeekAsync(line.StartTimeMs).ConfigureAwait(false);
    }

    public void NotifyManualScroll()
    {
        if (!IsManualScrolling)
        {
            IsManualScrolling = true;
        }

        _manualScrollResumeTimer.Stop();
        _manualScrollResumeTimer.Start();
    }

    public void ResumeAutoScroll()
    {
        _manualScrollResumeTimer.Stop();
        IsManualScrolling = false;
        if (_activeLineIndex >= 0)
        {
            ActiveLineChanged?.Invoke(_activeLineIndex);
        }
    }

    public async Task SetVolumeAsync(double volume0To1, bool forceImmediate = false)
    {
        var clamped = Math.Clamp(volume0To1, 0.0, 1.0);
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        Volume = clamped;
        _optimisticVolumeUntilUtcMs = now + 550;

        if (clamped > 0 && _playerState.IsMuted)
        {
            _playerState = _playerState with { IsMuted = false };
            OnPropertyChanged(nameof(IsMuted));
        }

        if (!forceImmediate && now - _lastVolumeSentUtcMs < 50)
        {
            return;
        }

        _lastVolumeSentUtcMs = now;
        await _server.SendCommandAsync(BridgeProtocol.CreateSetVolumeCommand(clamped)).ConfigureAwait(false);
    }

    public Task ChangeVolumeDeltaAsync(double delta) =>
        SetVolumeAsync(Volume + delta, forceImmediate: true);

    public Task TogglePlayAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.TogglePlay));

    public Task NextTrackAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.Next));

    public Task PrevTrackAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.Prev));

    public Task ToggleMuteAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.ToggleMute));

    public Task ToggleLikeAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.ToggleLike));

    public Task ToggleShuffleAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.ToggleShuffle));

    public Task CycleRepeatAsync() =>
        _server.SendCommandAsync(BridgeProtocol.CreateSimpleCommand(BridgeActions.CycleRepeat));

    private void RebuildGlassBrushes(Color sampledColor, bool force)
    {
        var diff = Math.Abs(sampledColor.R - _lastBackdropSample.R) +
                   Math.Abs(sampledColor.G - _lastBackdropSample.G) +
                   Math.Abs(sampledColor.B - _lastBackdropSample.B);
        if (!force && diff < 3)
        {
            return;
        }

        _lastBackdropSample = sampledColor;
        IslandGlassBackgroundBrush = CreateGlassBackgroundBrush(sampledColor, _accentColor);
        IslandGlassBorderBrush = CreateGlassBorderBrush(sampledColor);
    }

    private static Brush CreateGlassBackgroundBrush(Color backdrop, Color accent)
    {
        var topR = (byte)Math.Clamp((int)Math.Round((12 * 0.54) + (backdrop.R * 0.34) + (accent.R * 0.12)), 8, 92);
        var topG = (byte)Math.Clamp((int)Math.Round((13 * 0.54) + (backdrop.G * 0.34) + (accent.G * 0.12)), 8, 92);
        var topB = (byte)Math.Clamp((int)Math.Round((18 * 0.54) + (backdrop.B * 0.34) + (accent.B * 0.12)), 10, 96);

        var botR = (byte)Math.Clamp((int)Math.Round((10 * 0.62) + (backdrop.R * 0.38)), 6, 82);
        var botG = (byte)Math.Clamp((int)Math.Round((11 * 0.62) + (backdrop.G * 0.38)), 6, 82);
        var botB = (byte)Math.Clamp((int)Math.Round((16 * 0.62) + (backdrop.B * 0.38)), 8, 86);

        var brush = new LinearGradientBrush(
            Color.FromArgb(0xC8, topR, topG, topB),
            Color.FromArgb(0xB4, botR, botG, botB),
            new Point(0.5, 0.0),
            new Point(0.5, 1.0));
        brush.Freeze();
        return brush;
    }

    private static Brush CreateGlassBorderBrush(Color backdrop)
    {
        var topR = (byte)Math.Clamp((int)(210 + (backdrop.R * 0.16)), 180, 255);
        var topG = (byte)Math.Clamp((int)(215 + (backdrop.G * 0.16)), 180, 255);
        var topB = (byte)Math.Clamp((int)(225 + (backdrop.B * 0.16)), 180, 255);

        var brush = new LinearGradientBrush(
            Color.FromArgb(0x52, topR, topG, topB),
            Color.FromArgb(0x1E, 255, 255, 255),
            new Point(0.5, 0.0),
            new Point(0.5, 1.0));
        brush.Freeze();
        return brush;
    }

    private void OnServerConnectionChanged(bool connected)
    {
        _dispatcher.BeginInvoke(() =>
        {
            if (!connected)
            {
                _lyricsFallbackTimer.Stop();
                _translateCts?.Cancel();
                IsTranslating = false;
                _vocalTracker.Clear();
                ActiveLineProgress = 0.0;
                _disconnectedSinceUtcMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                _playerState = PlayerState.Disconnected;
                _lyricsPayload = LyricsPayload.Empty(string.Empty);
                LyricsLines.Clear();
                _activeLineIndex = -1;
                AlbumArt = null;
                AccentColor = DefaultAccentColor;
                DisplayPositionMs = 0;
                if (!_isRepairingBridge)
                {
                    LyricsStatusText = "Hãy mở Spotify Desktop (đã cài Spicetify bridge)";
                }
                RaiseAllPlayerProperties();
            }
            else
            {
                _disconnectedSinceUtcMs = 0;
                _playerState = _playerState with { Connected = true };
                OnPropertyChanged(nameof(IsConnected));
                OnPropertyChanged(nameof(Title));
                OnPropertyChanged(nameof(Artist));
                TrayMetadataChanged?.Invoke();

                _ = Task.Run(async () =>
                {
                    try
                    {
                        await Task.Delay(1200).ConfigureAwait(false);
                        await _dispatcher.InvokeAsync(async () =>
                        {
                            if (_server.IsConnected && !HasTrack)
                            {
                                await _server.SendCommandAsync(
                                    BridgeProtocol.CreateSimpleCommand(BridgeActions.RequestState)).ConfigureAwait(false);
                            }
                        });
                    }
                    catch
                    {
                        // Ignore startup state check failures.
                    }
                });
            }

            UpdateSyncTimerInterval();
        });
    }

    private void OnServerStateReceived(PlayerState incoming)
    {
        _dispatcher.BeginInvoke(() =>
        {
            var previousTrackId = _playerState.TrackId;
            var previousArtUrl = _playerState.ArtUrl;
            var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

            var effectiveState = incoming;
            if (now < _optimisticSeekUntilUtcMs && incoming.TrackId == previousTrackId)
            {
                var expectedPos = _optimisticSeekTargetMs + (incoming.IsPlaying ? Math.Max(0, now - _optimisticSeekSetAtUtcMs) : 0);
                if (Math.Abs(incoming.PositionMs - expectedPos) <= 1500)
                {
                    _optimisticSeekUntilUtcMs = 0;
                }
                else
                {
                    effectiveState = effectiveState with
                    {
                        PositionMs = expectedPos,
                        TimestampMs = now
                    };
                }
            }

            if (now < _optimisticVolumeUntilUtcMs)
            {
                effectiveState = effectiveState with { Volume = _volume };
            }

            _playerState = effectiveState;

            if (!string.Equals(previousTrackId, effectiveState.TrackId, StringComparison.Ordinal))
            {
                HandleTrackChanged(effectiveState);
            }
            else if (!string.Equals(previousArtUrl, effectiveState.ArtUrl, StringComparison.Ordinal))
            {
                _ = LoadAlbumArtAsync(effectiveState.ArtUrl, effectiveState.TrackId);
            }

            if (!_isUserSeeking)
            {
                DisplayPositionMs = LyricsSyncEngine.GetInterpolatedPositionMs(_playerState, now);
                UpdateActiveLineIndex((long)DisplayPositionMs);
            }

            Volume = _playerState.Volume;
            RaiseAllPlayerProperties();
            UpdateSyncTimerInterval();
        });
    }

    private void OnServerLyricsReceived(LyricsPayload payload)
    {
        _dispatcher.BeginInvoke(() =>
        {
            if (!string.Equals(payload.TrackId, _playerState.TrackId, StringComparison.Ordinal))
            {
                return;
            }

            _lyricsFallbackTimer.Stop();

            if (payload.HasLyrics)
            {
                ApplyLyricsPayload(payload);
            }
            else
            {
                _ = FetchLrclibFallbackAsync(_playerState);
            }
        });
    }

    private void HandleTrackChanged(PlayerState state)
    {
        _lrclibCts?.Cancel();
        _translateCts?.Cancel();
        IsTranslating = false;
        _lyricsFallbackTimer.Stop();
        IsManualScrolling = false;
        _manualScrollResumeTimer.Stop();
        _vocalTracker.Clear();
        ActiveLineProgress = 0.0;

        _lyricsPayload = LyricsPayload.Empty(state.TrackId);
        LyricsLines.Clear();
        _activeLineIndex = -1;
        AccentColor = DefaultAccentColor;
        OnPropertyChanged(nameof(HasLyrics));
        OnPropertyChanged(nameof(IsSyncedLyrics));
        OnPropertyChanged(nameof(ProviderLabel));

        if (string.IsNullOrWhiteSpace(state.TrackId))
        {
            AlbumArt = null;
            LyricsStatusText = "Chọn bài hát để phát";
        }
        else
        {
            LyricsStatusText = "Đang tải lời bài hát...";
            _ = LoadAlbumArtAsync(state.ArtUrl, state.TrackId);
            _lyricsFallbackTimer.Start();
        }
    }

    private async Task FetchLrclibFallbackAsync(PlayerState snapshot)
    {
        if (string.IsNullOrWhiteSpace(snapshot.TrackId) || string.IsNullOrWhiteSpace(snapshot.Title))
        {
            LyricsStatusText = "Không có lời bài hát";
            return;
        }

        _lrclibCts?.Cancel();
        var cts = new CancellationTokenSource();
        _lrclibCts = cts;

        try
        {
            var payload = await _lrclibClient.GetLyricsAsync(
                snapshot.TrackId,
                snapshot.Title,
                snapshot.Artist,
                snapshot.Album,
                snapshot.DurationMs,
                cts.Token).ConfigureAwait(false);

            await _dispatcher.InvokeAsync(() =>
            {
                if (cts.IsCancellationRequested ||
                    !string.Equals(snapshot.TrackId, _playerState.TrackId, StringComparison.Ordinal))
                {
                    return;
                }

                if (payload.HasLyrics)
                {
                    ApplyLyricsPayload(payload);
                }
                else
                {
                    LyricsLines.Clear();
                    _activeLineIndex = -1;
                    OnPropertyChanged(nameof(HasLyrics));
                    OnPropertyChanged(nameof(IsSyncedLyrics));
                    OnPropertyChanged(nameof(ProviderLabel));
                    LyricsStatusText = "Bài hát này chưa có lời";
                }
            });
        }
        catch (OperationCanceledException)
        {
            // Track changed while loading.
        }
    }

    private void ApplyLyricsPayload(LyricsPayload payload)
    {
        _lyricsPayload = payload;
        LyricsLines.Clear();
        foreach (var line in payload.Lines)
        {
            LyricsLines.Add(new LyricLineViewModel(line));
        }

        _activeLineIndex = -1;
        UpdateAccentFromHex(payload.AccentHex);
        OnPropertyChanged(nameof(HasLyrics));
        OnPropertyChanged(nameof(IsSyncedLyrics));
        OnPropertyChanged(nameof(ProviderLabel));
        LyricsStatusText = payload.HasLyrics ? string.Empty : "Bài hát này chưa có lời";

        UpdateActiveLineIndex((long)DisplayPositionMs, forceNotify: true);

        if (IsTranslationEnabled && payload.HasLyrics)
        {
            _ = TranslateActiveLyricsAsync();
        }
    }

    private async Task TranslateActiveLyricsAsync()
    {
        if (!IsTranslationEnabled || LyricsLines.Count == 0)
        {
            return;
        }

        _translateCts?.Cancel();
        var cts = new CancellationTokenSource();
        _translateCts = cts;

        var trackId = _playerState.TrackId;
        var targetLang = string.IsNullOrWhiteSpace(_settings.TranslationLanguage) ? "vi" : _settings.TranslationLanguage;
        var snapshotLines = LyricsLines.ToList();

        var needIndices = new List<int>();
        for (var i = 0; i < snapshotLines.Count; i++)
        {
            if (!snapshotLines[i].HasTranslation)
            {
                needIndices.Add(i);
            }
        }

        if (needIndices.Count == 0)
        {
            return;
        }

        IsTranslating = true;

        try
        {
            // Priority window: translate lines right around the current active line first
            var pivot = Math.Max(0, _activeLineIndex - 1);
            var priorityIndices = needIndices
                .Where(idx => idx >= pivot && idx < pivot + 7)
                .ToList();

            if (priorityIndices.Count > 0)
            {
                await TranslateIndexSliceAsync(priorityIndices, snapshotLines, trackId, targetLang, cts.Token)
                    .ConfigureAwait(false);
            }

            var remainingIndices = needIndices.Except(priorityIndices).ToList();
            if (remainingIndices.Count > 0)
            {
                await TranslateIndexSliceAsync(remainingIndices, snapshotLines, trackId, targetLang, cts.Token)
                    .ConfigureAwait(false);
            }
        }
        catch (OperationCanceledException)
        {
            // Cancelled on track switch or toggle off.
        }
        finally
        {
            await _dispatcher.InvokeAsync(() =>
            {
                if (ReferenceEquals(_translateCts, cts))
                {
                    IsTranslating = false;
                }
            });
        }
    }

    private async Task TranslateIndexSliceAsync(
        IReadOnlyList<int> indices,
        IReadOnlyList<LyricLineViewModel> snapshotLines,
        string trackId,
        string targetLang,
        CancellationToken ct)
    {
        var texts = indices.Select(idx => snapshotLines[idx].Text).ToList();
        var translated = await _translatorClient.TranslateBatchAsync(texts, targetLang, ct).ConfigureAwait(false);

        await _dispatcher.InvokeAsync(() =>
        {
            if (ct.IsCancellationRequested ||
                !IsTranslationEnabled ||
                !string.Equals(trackId, _playerState.TrackId, StringComparison.Ordinal))
            {
                return;
            }

            for (var k = 0; k < indices.Count && k < translated.Count; k++)
            {
                var lineVm = snapshotLines[indices[k]];
                if (!string.IsNullOrWhiteSpace(translated[k]))
                {
                    lineVm.SetTranslation(translated[k]);
                }
            }

            if (_isExpanded && !_isManualScrolling && _activeLineIndex >= 0)
            {
                ActiveLineChanged?.Invoke(_activeLineIndex);
            }
        });
    }

    private async Task LoadAlbumArtAsync(string artUrl, string trackId)
    {
        if (string.IsNullOrWhiteSpace(artUrl))
        {
            AlbumArt = null;
            return;
        }

        if (_artCache.TryGetValue(artUrl, out var cached))
        {
            AlbumArt = cached;
            return;
        }

        _artCts?.Cancel();
        var cts = new CancellationTokenSource();
        _artCts = cts;

        try
        {
            var bytes = await _artHttpClient.GetByteArrayAsync(artUrl, cts.Token).ConfigureAwait(false);
            if (cts.IsCancellationRequested)
            {
                return;
            }

            var bitmap = new BitmapImage();
            using (var ms = new MemoryStream(bytes))
            {
                bitmap.BeginInit();
                bitmap.CacheOption = BitmapCacheOption.OnLoad;
                bitmap.DecodePixelWidth = 128;
                bitmap.StreamSource = ms;
                bitmap.EndInit();
                bitmap.Freeze();
            }

            await _dispatcher.InvokeAsync(() =>
            {
                if (_artCache.Count > 24)
                {
                    _artCache.Clear();
                }
                _artCache[artUrl] = bitmap;

                if (string.Equals(trackId, _playerState.TrackId, StringComparison.Ordinal))
                {
                    AlbumArt = bitmap;
                }
            });
        }
        catch
        {
            // Ignore album art network error.
        }
    }

    private void OnSyncTick(object? sender, EventArgs e)
    {
        if (!_playerState.Connected || _isUserSeeking || !_playerState.IsPlaying)
        {
            return;
        }

        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var pos = LyricsSyncEngine.GetInterpolatedPositionMs(_playerState, now);
        DisplayPositionMs = pos;
        UpdateActiveLineIndex(pos);

        if (IsExpanded && _activeLineIndex >= 0)
        {
            var vocal = _audioVisualizer.GetVocalMetrics(_playerState.IsPlaying);
            ActiveLineProgress = _vocalTracker.Update(pos, _playerState.IsPlaying, vocal);
        }
    }

    private void UpdateActiveLineIndex(long positionMs, bool forceNotify = false)
    {
        if (!_lyricsPayload.IsSynced || LyricsLines.Count == 0)
        {
            _vocalTracker.Clear();
            ActiveLineProgress = 0.0;
            return;
        }

        var nextIndex = LyricsSyncEngine.FindActiveLineIndex(_lyricsPayload.Lines, positionMs);
        if (nextIndex == _activeLineIndex && !forceNotify)
        {
            return;
        }

        _activeLineIndex = nextIndex;
        for (var i = 0; i < LyricsLines.Count; i++)
        {
            LyricsLines[i].IsActive = i == nextIndex;
            LyricsLines[i].IsPast = nextIndex >= 0 && i < nextIndex;
        }

        if (nextIndex >= 0 && nextIndex < LyricsLines.Count)
        {
            var activeLine = LyricsLines[nextIndex];
            _vocalTracker.Reset(
                activeLine.StartTimeMs,
                activeLine.EndTimeMs,
                activeLine.Words.Count,
                activeLine.EstimatedSyllableCount,
                positionMs);
            ActiveLineProgress = _vocalTracker.Progress;
        }
        else
        {
            _vocalTracker.Clear();
            ActiveLineProgress = 0.0;
        }

        if (nextIndex >= 0 && IsExpanded && !IsManualScrolling)
        {
            ActiveLineChanged?.Invoke(nextIndex);
        }
    }

    private void UpdateSyncTimerInterval()
    {
        var desired = (IsExpanded && _playerState.IsPlaying)
            ? TimeSpan.FromMilliseconds(16)
            : TimeSpan.FromMilliseconds(150);

        if (_syncTimer.Interval != desired)
        {
            _syncTimer.Interval = desired;
        }
    }

    private void UpdateAccentFromHex(string? hex)
    {
        if (string.IsNullOrWhiteSpace(hex))
        {
            AccentColor = DefaultAccentColor;
            return;
        }

        try
        {
            var parsed = (Color)ColorConverter.ConvertFromString(hex);
            var maxChannel = Math.Max(parsed.R, Math.Max(parsed.G, parsed.B));
            if (maxChannel < 140)
            {
                var scale = maxChannel > 20 ? 185.0 / maxChannel : 1.0;
                byte r = (byte)Math.Clamp((int)(parsed.R * scale) + 35, 70, 245);
                byte g = (byte)Math.Clamp((int)(parsed.G * scale) + 35, 70, 245);
                byte b = (byte)Math.Clamp((int)(parsed.B * scale) + 35, 70, 245);
                parsed = Color.FromRgb(r, g, b);
            }
            AccentColor = parsed;
        }
        catch
        {
            AccentColor = DefaultAccentColor;
        }
    }

    private void RaiseAllPlayerProperties()
    {
        OnPropertyChanged(nameof(IsConnected));
        OnPropertyChanged(nameof(HasTrack));
        OnPropertyChanged(nameof(IsPlaying));
        OnPropertyChanged(nameof(Title));
        OnPropertyChanged(nameof(Artist));
        OnPropertyChanged(nameof(DurationMs));
        OnPropertyChanged(nameof(IsMuted));
        OnPropertyChanged(nameof(IsLiked));
        OnPropertyChanged(nameof(IsShuffle));
        OnPropertyChanged(nameof(RepeatMode));
        TrayMetadataChanged?.Invoke();
    }

    private void OnPropertyChanged([CallerMemberName] string? propertyName = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));

    public async ValueTask DisposeAsync()
    {
        _syncTimer.Stop();
        _manualScrollResumeTimer.Stop();
        _lyricsFallbackTimer.Stop();
        _artCts?.Cancel();
        _lrclibCts?.Cancel();
        _translateCts?.Cancel();
        _audioVisualizer.Dispose();
        _artHttpClient.Dispose();
        _lrclibClient.Dispose();
        _translatorClient.Dispose();
        await _server.DisposeAsync().ConfigureAwait(false);
    }
}
