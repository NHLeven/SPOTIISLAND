using System.Windows;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using Microsoft.Win32;
using SpotiIsland.App.Controls;
using SpotiIsland.App.Native;
using SpotiIsland.App.ViewModels;
using SpotiIsland.Core.Audio;
using SpotiIsland.Core.Layout;

namespace SpotiIsland.App;

public partial class MainWindow : Window
{
    private const double CompactPillWidth = 182;
    private const double CompactPillHeight = 36;
    private const double CompactPillRadius = 18;

    private const double ExpandedWidth = 436;
    private const double LyricsHeightNormal = 126;
    private const double LyricsHeightTranslated = 172;
    private const double ExpandedRadius = 26;

    private readonly IslandViewModel _viewModel;
    private readonly DispatcherTimer _singleClickTimer;
    private readonly DispatcherTimer _environmentTimer;
    private readonly DispatcherTimer _displayChangeTimer;
    private readonly DispatcherTimer _dpiVerifyTimer;
    private readonly BackdropColorSampler _backdropSampler = new();
    private readonly double[] _audioLevelsScratch = new double[SpectrumAnalyzer.BandCount];

    private IntPtr _selfHwnd;
    private IslandDisplayMode _displayMode = IslandDisplayMode.Normal;
    private long _lastBackdropSampleUtcMs;
    private bool _isMorphingToSpotify;
    private bool _isVisualizerRenderingHooked;
    private bool _pendingTopologyReCenter;
    private bool _verifyPreferPrimary;

    private bool _isShellPointerDown;
    private bool _didShellDrag;
    private bool _doubleClickHandled;
    private Point _shellDownPoint;

    private bool _lyricsPointerDown;
    private bool _lyricsDidDrag;
    private Point _lyricsDragOrigin;
    private double _lyricsStartOffset;
    private LyricLineViewModel? _pressedLyricLine;

    private bool _isAutoScrolling;
    private double _targetScrollOffset;
    private bool _isScrollRenderingHooked;

    public MainWindow(IslandViewModel viewModel)
    {
        InitializeComponent();
        _viewModel = viewModel;
        DataContext = _viewModel;

        _singleClickTimer = new DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(220)
        };
        _singleClickTimer.Tick += (_, _) =>
        {
            _singleClickTimer.Stop();
            ToggleExpanded();
        };

        _environmentTimer = new DispatcherTimer(DispatcherPriority.Background)
        {
            Interval = TimeSpan.FromMilliseconds(110)
        };
        _environmentTimer.Tick += OnEnvironmentTick;

        _displayChangeTimer = new DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(180)
        };
        _displayChangeTimer.Tick += OnDisplayChangeSettled;

        _dpiVerifyTimer = new DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(90)
        };
        _dpiVerifyTimer.Tick += OnDpiVerifyTick;

        _viewModel.ActiveLineChanged += OnActiveLineChanged;
        _viewModel.TranslationModeChanged += OnTranslationModeChanged;

        SourceInitialized += MainWindow_SourceInitialized;
        Loaded += MainWindow_Loaded;
        DpiChanged += MainWindow_DpiChanged;
        SystemEvents.DisplaySettingsChanged += SystemEvents_DisplaySettingsChanged;
        Deactivated += MainWindow_Deactivated;
        Closed += MainWindow_Closed;
    }

    private void MainWindow_SourceInitialized(object? sender, EventArgs e)
    {
        _selfHwnd = new WindowInteropHelper(this).Handle;
        Win32Interop.ApplyToolWindowStyle(this);

        if (_viewModel.Settings.HasCustomPosition)
        {
            Left = _viewModel.Settings.WindowLeft;
            Top = _viewModel.Settings.WindowTop;
            ClampToWorkArea();
        }
        else
        {
            SnapToTopCenter(saveClear: false, preferPrimary: true);
        }

        LyricsBorder.Height = _viewModel.IsTranslationEnabled ? LyricsHeightTranslated : LyricsHeightNormal;
        var verticalCenterPad = _viewModel.IsTranslationEnabled ? 56.0 : 42.0;
        LyricsItemsControl.Margin = new Thickness(0, verticalCenterPad, 0, verticalCenterPad);

        if (!_viewModel.IsExpanded)
        {
            IslandShell.Width = CompactPillWidth;
            IslandShell.Height = CompactPillHeight;
            IslandShell.CornerRadius = new CornerRadius(CompactPillRadius);
        }

        HookVisualizerRendering();
        _environmentTimer.Start();
    }

    private void MainWindow_Loaded(object sender, RoutedEventArgs e)
    {
        if (!_viewModel.Settings.HasCustomPosition)
        {
            SnapToTopCenter(saveClear: false, preferPrimary: true);
        }
        else
        {
            ClampToWorkArea();
        }
    }

    private void SystemEvents_DisplaySettingsChanged(object? sender, EventArgs e)
    {
        Dispatcher.BeginInvoke(() =>
        {
            _pendingTopologyReCenter = true;
            _displayChangeTimer.Stop();
            _displayChangeTimer.Start();
        });
    }

    private void MainWindow_DpiChanged(object sender, DpiChangedEventArgs e)
    {
        _displayChangeTimer.Stop();
        _displayChangeTimer.Start();
    }

    private void OnDisplayChangeSettled(object? sender, EventArgs e)
    {
        _displayChangeTimer.Stop();
        var topologyChanged = _pendingTopologyReCenter;
        _pendingTopologyReCenter = false;

        if (!_viewModel.Settings.HasCustomPosition)
        {
            SnapToTopCenter(saveClear: false, preferPrimary: topologyChanged);
        }
        else
        {
            ClampToWorkArea();
        }
    }

    private void MainWindow_Deactivated(object? sender, EventArgs e)
    {
        if (_viewModel.AutoCollapseOnDeactivate && _viewModel.IsExpanded)
        {
            SetExpanded(false);
        }
    }

    private void MainWindow_Closed(object? sender, EventArgs e)
    {
        _singleClickTimer.Stop();
        _environmentTimer.Stop();
        _displayChangeTimer.Stop();
        _dpiVerifyTimer.Stop();
        SystemEvents.DisplaySettingsChanged -= SystemEvents_DisplaySettingsChanged;
        UnhookSmoothScroll();
        UnhookVisualizerRendering();
        _backdropSampler.Dispose();
    }

    public void ToggleExpanded() => SetExpanded(!_viewModel.IsExpanded);

    public void SetExpanded(bool expand)
    {
        if (_viewModel.IsExpanded == expand)
        {
            return;
        }

        _viewModel.IsExpanded = expand;
        AnimateIslandMorph(expand);
    }

    public void SnapToTopCenter(bool saveClear) => SnapToTopCenter(saveClear, preferPrimary: false);

    public void SnapToTopCenter(bool saveClear, bool preferPrimary)
    {
        if (_selfHwnd != IntPtr.Zero)
        {
            var monitor = Win32Interop.GetMonitorWorkAreaPx(_selfHwnd, preferPrimary);
            var winRect = Win32Interop.GetWindowRectPx(_selfHwnd);
            var effectiveWidthDip = Width;
            if (winRect is { Width: > 0 } r && monitor.DpiScaleX > 0.1)
            {
                var currentMon = Win32Interop.GetMonitorWorkAreaPx(_selfHwnd, usePrimaryMonitor: false);
                if (Math.Abs(currentMon.DpiScaleX - monitor.DpiScaleX) < 0.02)
                {
                    effectiveWidthDip = r.Width / monitor.DpiScaleX;
                }
            }

            var placement = MonitorPlacementMath.ComputeTopCenterPx(
                monitor.WorkAreaPx,
                effectiveWidthDip,
                monitor.DpiScaleX,
                monitor.DpiScaleY);
            Win32Interop.MoveWindowPx(_selfHwnd, placement.LeftPx, placement.TopPx);
            ScheduleDpiCenterVerify(preferPrimary);
        }
        else
        {
            var workArea = Win32Interop.GetWorkAreaDip(this, null);
            Left = workArea.Left + ((workArea.Width - Width) / 2.0);
            Top = workArea.Top + 4;
        }

        if (saveClear)
        {
            _viewModel.ClearCustomPosition();
        }
    }

    private void ScheduleDpiCenterVerify(bool preferPrimary)
    {
        _verifyPreferPrimary = preferPrimary;
        _dpiVerifyTimer.Stop();
        _dpiVerifyTimer.Start();
    }

    private void OnDpiVerifyTick(object? sender, EventArgs e)
    {
        _dpiVerifyTimer.Stop();
        if (_selfHwnd == IntPtr.Zero || _viewModel.Settings.HasCustomPosition)
        {
            return;
        }

        var monitor = Win32Interop.GetMonitorWorkAreaPx(_selfHwnd, _verifyPreferPrimary);
        var winRect = Win32Interop.GetWindowRectPx(_selfHwnd);
        var effectiveWidthDip = (winRect is { Width: > 0 } r && monitor.DpiScaleX > 0.1)
            ? (r.Width / monitor.DpiScaleX)
            : Width;

        var placement = MonitorPlacementMath.ComputeTopCenterPx(
            monitor.WorkAreaPx,
            effectiveWidthDip,
            monitor.DpiScaleX,
            monitor.DpiScaleY);

        if (winRect is null ||
            Math.Abs(winRect.Value.Left - placement.LeftPx) > 1 ||
            Math.Abs(winRect.Value.Top - placement.TopPx) > 1)
        {
            Win32Interop.MoveWindowPx(_selfHwnd, placement.LeftPx, placement.TopPx);
        }
    }

    public void LaunchSpotifyWithMorph()
    {
        if (_isMorphingToSpotify)
        {
            return;
        }

        _isMorphingToSpotify = true;
        _singleClickTimer.Stop();

        var duration = TimeSpan.FromMilliseconds(210);
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };

        ShellScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(1.28, duration) { EasingFunction = ease });
        ShellScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(1.28, duration) { EasingFunction = ease });
        ShellTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(26, duration) { EasingFunction = ease });
        IslandShell.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, duration) { EasingFunction = ease });
        IslandShell.IsHitTestVisible = false;

        SpotifyWindowActivator.FocusOrLaunchSpotify();

        var settleTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(260) };
        settleTimer.Tick += (_, _) =>
        {
            settleTimer.Stop();
            if (_viewModel.IsExpanded)
            {
                SetExpanded(false);
            }
            _isMorphingToSpotify = false;

            if (!_viewModel.HideWhenSpotifyVisible)
            {
                ApplyDisplayModeTransition(IslandDisplayMode.Normal, force: true);
            }
        };
        settleTimer.Start();
    }

    private double ComputeTargetExpandedHeight()
    {
        var prevVis = ExpandedLayer.Visibility;
        if (prevVis != Visibility.Visible)
        {
            ExpandedLayer.Visibility = Visibility.Visible;
        }

        var contentWidth = Math.Max(100.0, ExpandedWidth - 2.0 - ExpandedLayer.Margin.Left - ExpandedLayer.Margin.Right);
        var headerHeight = MeasureElementHeight(HeaderBar, contentWidth, 42.0);
        var seekHeight = MeasureElementHeight(SeekSection, contentWidth, 38.0);
        var controlsHeight = MeasureElementHeight(ControlsSection, contentWidth, 40.0);

        if (prevVis != Visibility.Visible)
        {
            ExpandedLayer.Visibility = prevVis;
        }

        var targetLyricsHeight = _viewModel.IsTranslationEnabled ? LyricsHeightTranslated : LyricsHeightNormal;
        var lyricsSlot = targetLyricsHeight + LyricsBorder.Margin.Top + LyricsBorder.Margin.Bottom;
        var volumeSlot = VolumeBar.Height + VolumeBar.Margin.Top + VolumeBar.Margin.Bottom;
        var chromePadding = ExpandedLayer.Margin.Top + ExpandedLayer.Margin.Bottom + 2.0;

        return Math.Ceiling(chromePadding + headerHeight + lyricsSlot + seekHeight + controlsHeight + volumeSlot);
    }

    private static double MeasureElementHeight(FrameworkElement element, double availableWidth, double fallback)
    {
        element.Measure(new Size(availableWidth, double.PositiveInfinity));
        var measured = element.DesiredSize.Height;
        return measured > 1.0 ? measured : fallback;
    }

    private void OnTranslationModeChanged(bool enabled)
    {
        var verticalCenterPad = enabled ? 56.0 : 42.0;
        LyricsItemsControl.Margin = new Thickness(0, verticalCenterPad, 0, verticalCenterPad);

        var targetLyricsHeight = enabled ? LyricsHeightTranslated : LyricsHeightNormal;
        var targetShellHeight = ComputeTargetExpandedHeight();
        var duration = TimeSpan.FromMilliseconds(210);

        LyricsBorder.BeginAnimation(HeightProperty, new DoubleAnimation(targetLyricsHeight, duration)
        {
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
        });

        if (!_viewModel.IsExpanded)
        {
            return;
        }

        IslandShell.BeginAnimation(HeightProperty, new DoubleAnimation(targetShellHeight, duration)
        {
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
        });

        if (_viewModel.ActiveLineIndex >= 0 && !_viewModel.IsManualScrolling)
        {
            ScrollToLine(_viewModel.ActiveLineIndex, immediate: false);
        }
    }

    private void OnEnvironmentTick(object? sender, EventArgs e)
    {
        if (_selfHwnd == IntPtr.Zero || _isMorphingToSpotify || !IsLoaded)
        {
            return;
        }

        if (!_viewModel.IsConnected)
        {
            _viewModel.CheckBridgeHealth();
        }

        var nominalRectPx = GetNominalIslandRectPx();
        var nextMode = WindowVisibilityMonitor.EvaluateDisplayMode(
            _selfHwnd,
            nominalRectPx,
            _viewModel.HideWhenSpotifyVisible,
            _viewModel.HideInFullscreen,
            _viewModel.IsExpanded,
            _displayMode == IslandDisplayMode.FullscreenHoverVisible);

        if (nextMode != _displayMode)
        {
            ApplyDisplayModeTransition(nextMode, force: false);
        }

        if (_displayMode is IslandDisplayMode.Normal or IslandDisplayMode.FullscreenHoverVisible)
        {
            var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            if (now - _lastBackdropSampleUtcMs >= 150)
            {
                _lastBackdropSampleUtcMs = now;
                var sampled = _backdropSampler.SampleAroundRect(nominalRectPx);
                _viewModel.UpdateBackdropColor(sampled);
            }
        }
    }

    private void ApplyDisplayModeTransition(IslandDisplayMode mode, bool force)
    {
        if (!force && _displayMode == mode)
        {
            return;
        }

        _displayMode = mode;

        switch (mode)
        {
            case IslandDisplayMode.HiddenBySpotify:
            {
                if (_viewModel.IsExpanded)
                {
                    SetExpanded(false);
                }
                _viewModel.SetVisualizerActive(false);
                UnhookVisualizerRendering();
                IslandShell.IsHitTestVisible = false;

                var dur = TimeSpan.FromMilliseconds(180);
                var ease = new CubicEase { EasingMode = EasingMode.EaseIn };
                ShellScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.86, dur) { EasingFunction = ease });
                ShellScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.86, dur) { EasingFunction = ease });
                ShellTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(-10, dur) { EasingFunction = ease });
                IslandShell.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, dur) { EasingFunction = ease });
                break;
            }
            case IslandDisplayMode.FullscreenTucked:
            {
                _viewModel.SetVisualizerActive(false);
                UnhookVisualizerRendering();
                IslandShell.IsHitTestVisible = false;

                var dur = TimeSpan.FromMilliseconds(200);
                var ease = new CubicEase { EasingMode = EasingMode.EaseIn };
                ShellScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.95, dur) { EasingFunction = ease });
                ShellScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.95, dur) { EasingFunction = ease });
                ShellTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(-58, dur) { EasingFunction = ease });
                IslandShell.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, dur) { EasingFunction = ease });
                break;
            }
            case IslandDisplayMode.Normal:
            case IslandDisplayMode.FullscreenHoverVisible:
            {
                _viewModel.SetVisualizerActive(true);
                HookVisualizerRendering();
                IslandShell.IsHitTestVisible = true;

                var dur = TimeSpan.FromMilliseconds(250);
                IEasingFunction ease = mode == IslandDisplayMode.FullscreenHoverVisible
                    ? new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.28 }
                    : new CubicEase { EasingMode = EasingMode.EaseOut };

                ShellScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(1.0, dur) { EasingFunction = ease });
                ShellScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(1.0, dur) { EasingFunction = ease });
                ShellTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(0.0, dur) { EasingFunction = ease });
                IslandShell.BeginAnimation(OpacityProperty, new DoubleAnimation(1.0, dur) { EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut } });
                break;
            }
        }
    }

    private Rect GetNominalIslandRectPx()
    {
        var dpi = VisualTreeHelper.GetDpi(this);
        var shellWidth = IslandShell.ActualWidth > 0 ? IslandShell.ActualWidth : CompactPillWidth;
        var shellHeight = IslandShell.ActualHeight > 0 ? IslandShell.ActualHeight : CompactPillHeight;
        var winRect = Win32Interop.GetWindowRectPx(_selfHwnd);
        if (winRect is { } r)
        {
            var leftPx = r.Left + ((r.Width - (shellWidth * dpi.DpiScaleX)) * 0.5);
            var topPx = r.Top + (10.0 * dpi.DpiScaleY);
            return new Rect(leftPx, topPx, shellWidth * dpi.DpiScaleX, shellHeight * dpi.DpiScaleY);
        }

        var source = PresentationSource.FromVisual(this);
        var toDevice = source?.CompositionTarget?.TransformToDevice ?? Matrix.Identity;

        var shellLeftDip = Left + ((Width - shellWidth) * 0.5);
        var shellTopDip = Top + 10.0;

        var topLeftPx = toDevice.Transform(new Point(shellLeftDip, shellTopDip));
        var bottomRightPx = toDevice.Transform(new Point(shellLeftDip + shellWidth, shellTopDip + shellHeight));
        return new Rect(topLeftPx, bottomRightPx);
    }

    private void HookVisualizerRendering()
    {
        if (!_isVisualizerRenderingHooked)
        {
            CompositionTarget.Rendering += OnVisualizerRendering;
            _isVisualizerRenderingHooked = true;
        }
    }

    private void UnhookVisualizerRendering()
    {
        if (_isVisualizerRenderingHooked)
        {
            CompositionTarget.Rendering -= OnVisualizerRendering;
            _isVisualizerRenderingHooked = false;
        }
    }

    private void OnVisualizerRendering(object? sender, EventArgs e)
    {
        if (_viewModel.IsExpanded)
        {
            return;
        }

        _viewModel.SampleAudioLevels(_audioLevelsScratch);
        CompactEqBars.SetLiveLevels(_audioLevelsScratch);
    }

    private void ClampToWorkArea()
    {
        if (_selfHwnd == IntPtr.Zero)
        {
            return;
        }

        var winRect = Win32Interop.GetWindowRectPx(_selfHwnd);
        if (winRect is null)
        {
            return;
        }

        var monitor = Win32Interop.GetMonitorWorkAreaPx(_selfHwnd, usePrimaryMonitor: false);
        var placement = MonitorPlacementMath.ComputeSnapOrClampPx(
            winRect.Value,
            monitor.WorkAreaPx,
            Width,
            monitor.DpiScaleX,
            monitor.DpiScaleY,
            snapThresholdDip: -1.0,
            topSnapThresholdDip: -1.0);

        if (placement.LeftPx != winRect.Value.Left || placement.TopPx != winRect.Value.Top)
        {
            Win32Interop.MoveWindowPx(_selfHwnd, placement.LeftPx, placement.TopPx);
        }
    }

    private void SnapHorizontallyIfNearTopCenter()
    {
        if (_selfHwnd == IntPtr.Zero)
        {
            return;
        }

        var winRect = Win32Interop.GetWindowRectPx(_selfHwnd);
        if (winRect is null)
        {
            ClampToWorkArea();
            return;
        }

        var monitor = Win32Interop.GetMonitorWorkAreaPx(_selfHwnd, usePrimaryMonitor: false);
        var placement = MonitorPlacementMath.ComputeSnapOrClampPx(
            winRect.Value,
            monitor.WorkAreaPx,
            Width,
            monitor.DpiScaleX,
            monitor.DpiScaleY);

        Win32Interop.MoveWindowPx(_selfHwnd, placement.LeftPx, placement.TopPx);

        if (placement.IsCentered)
        {
            _viewModel.ClearCustomPosition();
            ScheduleDpiCenterVerify(preferPrimary: false);
        }
        else
        {
            _viewModel.SavePosition(Left, Top);
        }
    }

    private void AnimateIslandMorph(bool expand)
    {
        var duration = expand ? TimeSpan.FromMilliseconds(310) : TimeSpan.FromMilliseconds(240);
        IEasingFunction ease = expand
            ? new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.22 }
            : new CubicEase { EasingMode = EasingMode.EaseInOut };

        if (expand)
        {
            LyricsBorder.BeginAnimation(HeightProperty, null);
            LyricsBorder.Height = _viewModel.IsTranslationEnabled ? LyricsHeightTranslated : LyricsHeightNormal;
        }

        var targetHeight = expand ? ComputeTargetExpandedHeight() : CompactPillHeight;

        var widthAnim = new DoubleAnimation(expand ? ExpandedWidth : CompactPillWidth, duration)
        {
            EasingFunction = ease
        };
        var heightAnim = new DoubleAnimation(targetHeight, duration)
        {
            EasingFunction = ease
        };
        var radiusAnim = new CornerRadiusAnimation
        {
            From = IslandShell.CornerRadius,
            To = new CornerRadius(expand ? ExpandedRadius : CompactPillRadius),
            Duration = duration,
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseInOut }
        };

        IslandShell.BeginAnimation(WidthProperty, widthAnim);
        IslandShell.BeginAnimation(HeightProperty, heightAnim);
        IslandShell.BeginAnimation(System.Windows.Controls.Border.CornerRadiusProperty, radiusAnim);

        if (expand)
        {
            CompactLayer.Visibility = Visibility.Collapsed;
            CompactLayer.Opacity = 0;

            ExpandedLayer.Visibility = Visibility.Visible;
            ExpandedLayer.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(210))
            {
                BeginTime = TimeSpan.FromMilliseconds(55),
                EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
            });

            if (_viewModel.ActiveLineIndex >= 0 && !_viewModel.IsManualScrolling)
            {
                ScrollToLine(_viewModel.ActiveLineIndex, immediate: true);
            }
        }
        else
        {
            ExpandedLayer.Visibility = Visibility.Collapsed;
            ExpandedLayer.Opacity = 0;

            CompactLayer.Visibility = Visibility.Visible;
            CompactLayer.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(180))
            {
                BeginTime = TimeSpan.FromMilliseconds(45),
                EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
            });
        }
    }

    private void IslandContentHost_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        var radius = IslandShell.CornerRadius.TopLeft;
        if (e.NewSize.Width > 0 && e.NewSize.Height > 0)
        {
            IslandContentHost.Clip = new RectangleGeometry(
                new Rect(0, 0, e.NewSize.Width, e.NewSize.Height),
                radius,
                radius);
        }
    }

    private void IslandShell_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.OriginalSource is DependencyObject source && IsInteractiveControl(source))
        {
            return;
        }

        if (e.ClickCount >= 2)
        {
            _singleClickTimer.Stop();
            _doubleClickHandled = true;
            _isShellPointerDown = false;
            _didShellDrag = false;
            LaunchSpotifyWithMorph();
            e.Handled = true;
            return;
        }

        _doubleClickHandled = false;
        _isShellPointerDown = true;
        _didShellDrag = false;
        _shellDownPoint = e.GetPosition(this);
    }

    private void IslandShell_MouseMove(object sender, MouseEventArgs e)
    {
        if (!_isShellPointerDown || e.LeftButton != MouseButtonState.Pressed)
        {
            return;
        }

        var pos = e.GetPosition(this);
        if (Math.Abs(pos.X - _shellDownPoint.X) > 6 || Math.Abs(pos.Y - _shellDownPoint.Y) > 6)
        {
            _isShellPointerDown = false;
            _didShellDrag = true;
            _singleClickTimer.Stop();

            try
            {
                DragMove();
                SnapHorizontallyIfNearTopCenter();
            }
            catch
            {
                // Ignore DragMove exceptions if mouse button was already released.
            }
        }
    }

    private void IslandShell_MouseLeftButtonUp(object sender, MouseButtonEventArgs e)
    {
        if (_doubleClickHandled)
        {
            _doubleClickHandled = false;
            _isShellPointerDown = false;
            return;
        }

        if (_isShellPointerDown && !_didShellDrag)
        {
            _isShellPointerDown = false;
            _singleClickTimer.Stop();
            _singleClickTimer.Start();
            e.Handled = true;
        }
        else
        {
            _isShellPointerDown = false;
            _didShellDrag = false;
        }
    }

    private void IslandShell_MouseRightButtonUp(object sender, MouseButtonEventArgs e)
    {
        MenuTranslateLyrics.IsChecked = _viewModel.IsTranslationEnabled;
        MenuHideSpotify.IsChecked = _viewModel.HideWhenSpotifyVisible;
        MenuHideFullscreen.IsChecked = _viewModel.HideInFullscreen;
        MenuAutoCollapse.IsChecked = _viewModel.AutoCollapseOnDeactivate;
        MenuStartup.IsChecked = _viewModel.IsStartupEnabled;
    }

    private bool IsInteractiveControl(DependencyObject source)
    {
        var current = source;
        while (current is not null && !ReferenceEquals(current, IslandShell))
        {
            if (current is ButtonBase or SmoothSeekSlider or DirectionalVolumeBar or System.Windows.Controls.Primitives.ScrollBar)
            {
                return true;
            }
            if (ReferenceEquals(current, LyricsScrollViewer))
            {
                return true;
            }
            current = GetParentObject(current);
        }
        return false;
    }

    // --- Lyrics Drag-to-Scroll & Click-to-Seek ---

    private void LyricsScrollViewer_PreviewMouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.OriginalSource is DependencyObject source && FindAncestor<System.Windows.Controls.Primitives.ScrollBar>(source) is not null)
        {
            return;
        }

        _lyricsPointerDown = true;
        _lyricsDidDrag = false;
        _lyricsDragOrigin = e.GetPosition(LyricsScrollViewer);
        _lyricsStartOffset = LyricsScrollViewer.VerticalOffset;
        _pressedLyricLine = e.OriginalSource is DependencyObject dep ? FindLyricLine(dep) : null;
    }

    private void LyricsScrollViewer_PreviewMouseMove(object sender, MouseEventArgs e)
    {
        if (!_lyricsPointerDown || e.LeftButton != MouseButtonState.Pressed)
        {
            return;
        }

        var pos = e.GetPosition(LyricsScrollViewer);
        var dy = pos.Y - _lyricsDragOrigin.Y;
        var dx = pos.X - _lyricsDragOrigin.X;

        if (!_lyricsDidDrag && (Math.Abs(dy) > 6 || Math.Abs(dx) > 6))
        {
            _lyricsDidDrag = true;
            _isAutoScrolling = false;
            UnhookSmoothScroll();
            _viewModel.NotifyManualScroll();
            LyricsScrollViewer.CaptureMouse();
        }

        if (_lyricsDidDrag)
        {
            var nextOffset = Math.Clamp(_lyricsStartOffset - dy, 0, LyricsScrollViewer.ScrollableHeight);
            LyricsScrollViewer.ScrollToVerticalOffset(nextOffset);
            e.Handled = true;
        }
    }

    private void LyricsScrollViewer_PreviewMouseLeftButtonUp(object sender, MouseButtonEventArgs e)
    {
        if (!_lyricsPointerDown)
        {
            return;
        }

        var wasDrag = _lyricsDidDrag;
        var line = _pressedLyricLine;

        _lyricsPointerDown = false;
        _lyricsDidDrag = false;
        _pressedLyricLine = null;

        if (LyricsScrollViewer.IsMouseCaptured)
        {
            LyricsScrollViewer.ReleaseMouseCapture();
        }

        if (!wasDrag && line is { IsSynced: true })
        {
            _ = _viewModel.SeekToLyricLineAsync(line);
            e.Handled = true;
        }
        else if (wasDrag)
        {
            e.Handled = true;
        }
    }

    private void LyricsScrollViewer_PreviewMouseWheel(object sender, MouseWheelEventArgs e)
    {
        _isAutoScrolling = false;
        UnhookSmoothScroll();
        _viewModel.NotifyManualScroll();
    }

    private void OnActiveLineChanged(int index) => ScrollToLine(index, immediate: false);

    private void ScrollToLine(int index, bool immediate)
    {
        if (index < 0 || !_viewModel.IsExpanded || _viewModel.IsManualScrolling)
        {
            return;
        }

        Dispatcher.BeginInvoke(DispatcherPriority.Loaded, () =>
        {
            if (index >= LyricsItemsControl.Items.Count || _viewModel.IsManualScrolling)
            {
                return;
            }

            if (LyricsItemsControl.ItemContainerGenerator.ContainerFromIndex(index) is not FrameworkElement container)
            {
                return;
            }

            var transform = container.TransformToAncestor(LyricsItemsControl);
            var itemTopInContent = transform.Transform(new Point(0, 0)).Y + LyricsItemsControl.Margin.Top;
            var viewport = LyricsScrollViewer.ViewportHeight;
            if (viewport <= 0)
            {
                return;
            }

            var target = itemTopInContent - (viewport / 2.0) + (container.ActualHeight / 2.0);
            _targetScrollOffset = Math.Clamp(target, 0, LyricsScrollViewer.ScrollableHeight);

            if (immediate)
            {
                _isAutoScrolling = false;
                UnhookSmoothScroll();
                LyricsScrollViewer.ScrollToVerticalOffset(_targetScrollOffset);
                return;
            }

            _isAutoScrolling = true;
            HookSmoothScroll();
        });
    }

    private void HookSmoothScroll()
    {
        if (!_isScrollRenderingHooked)
        {
            CompositionTarget.Rendering += OnCompositionRendering;
            _isScrollRenderingHooked = true;
        }
    }

    private void UnhookSmoothScroll()
    {
        if (_isScrollRenderingHooked)
        {
            CompositionTarget.Rendering -= OnCompositionRendering;
            _isScrollRenderingHooked = false;
        }
    }

    private void OnCompositionRendering(object? sender, EventArgs e)
    {
        if (!_isAutoScrolling || _viewModel.IsManualScrolling || !_viewModel.IsExpanded)
        {
            _isAutoScrolling = false;
            UnhookSmoothScroll();
            return;
        }

        var current = LyricsScrollViewer.VerticalOffset;
        var diff = _targetScrollOffset - current;
        if (Math.Abs(diff) < 0.6)
        {
            LyricsScrollViewer.ScrollToVerticalOffset(_targetScrollOffset);
            _isAutoScrolling = false;
            UnhookSmoothScroll();
            return;
        }

        LyricsScrollViewer.ScrollToVerticalOffset(current + (diff * 0.16));
    }

    private static LyricLineViewModel? FindLyricLine(DependencyObject origin)
    {
        var current = origin;
        while (current is not null)
        {
            if (current is FrameworkElement fe && fe.DataContext is LyricLineViewModel vm)
            {
                return vm;
            }
            current = GetParentObject(current);
        }
        return null;
    }

    private static T? FindAncestor<T>(DependencyObject origin) where T : DependencyObject
    {
        var current = origin;
        while (current is not null)
        {
            if (current is T typed)
            {
                return typed;
            }
            current = GetParentObject(current);
        }
        return null;
    }

    private static DependencyObject? GetParentObject(DependencyObject current)
    {
        if (current is Visual || current is System.Windows.Media.Media3D.Visual3D)
        {
            return VisualTreeHelper.GetParent(current) ?? LogicalTreeHelper.GetParent(current);
        }

        if (current is ContentElement contentElement)
        {
            return ContentOperations.GetParent(contentElement) ?? LogicalTreeHelper.GetParent(contentElement);
        }

        return LogicalTreeHelper.GetParent(current);
    }

    // --- Button, Slider & Keyboard Handlers ---

    private void CollapseButton_Click(object sender, RoutedEventArgs e) => SetExpanded(false);
    private void ResumeSyncButton_Click(object sender, RoutedEventArgs e) => _viewModel.ResumeAutoScroll();
    private void LikeButton_Click(object sender, RoutedEventArgs e) => _ = _viewModel.ToggleLikeAsync();
    private void TranslateButton_Click(object sender, RoutedEventArgs e) => _viewModel.IsTranslationEnabled = !_viewModel.IsTranslationEnabled;
    private void ShuffleButton_Click(object sender, RoutedEventArgs e) => _ = _viewModel.ToggleShuffleAsync();
    private void PrevButton_Click(object sender, RoutedEventArgs e) => _ = _viewModel.PrevTrackAsync();
    private void PlayPauseButton_Click(object sender, RoutedEventArgs e) => _ = _viewModel.TogglePlayAsync();
    private void NextButton_Click(object sender, RoutedEventArgs e) => _ = _viewModel.NextTrackAsync();
    private void RepeatButton_Click(object sender, RoutedEventArgs e) => _ = _viewModel.CycleRepeatAsync();

    private void VolumeBar_VolumeChanged(double volume, bool isFinal) =>
        _ = _viewModel.SetVolumeAsync(volume, forceImmediate: isFinal);

    private void VolumeBar_MuteToggled() =>
        _ = _viewModel.ToggleMuteAsync();

    private void ProgressSlider_SeekStarted() => _viewModel.BeginSeek();
    private void ProgressSlider_SeekPreviewChanged(double ms) => _viewModel.UpdateSeekPreview(ms);
    private void ProgressSlider_SeekCommitted(double ms) => _ = _viewModel.CommitSeekAsync(ms);

    private void Window_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        switch (e.Key)
        {
            case Key.Escape when _viewModel.IsExpanded:
                SetExpanded(false);
                e.Handled = true;
                break;
            case Key.Space:
                _ = _viewModel.TogglePlayAsync();
                e.Handled = true;
                break;
            case Key.Left:
                _ = _viewModel.CommitSeekAsync(_viewModel.DisplayPositionMs - 5000);
                e.Handled = true;
                break;
            case Key.Right:
                _ = _viewModel.CommitSeekAsync(_viewModel.DisplayPositionMs + 5000);
                e.Handled = true;
                break;
            case Key.Up:
                _ = _viewModel.ChangeVolumeDeltaAsync(0.05);
                e.Handled = true;
                break;
            case Key.Down:
                _ = _viewModel.ChangeVolumeDeltaAsync(-0.05);
                e.Handled = true;
                break;
        }
    }

    private void ContextToggleExpand_Click(object sender, RoutedEventArgs e) => ToggleExpanded();
    private void ContextOpenSpotify_Click(object sender, RoutedEventArgs e) => LaunchSpotifyWithMorph();
    private void ContextSnapCenter_Click(object sender, RoutedEventArgs e) => SnapToTopCenter(saveClear: true);
    private void ContextRepairBridge_Click(object sender, RoutedEventArgs e) => _ = _viewModel.RepairSpicetifyBridgeAsync();
    private void ContextTranslate_Click(object sender, RoutedEventArgs e) => _viewModel.IsTranslationEnabled = MenuTranslateLyrics.IsChecked;
    private void ContextHideSpotify_Click(object sender, RoutedEventArgs e) => _viewModel.HideWhenSpotifyVisible = MenuHideSpotify.IsChecked;
    private void ContextHideFullscreen_Click(object sender, RoutedEventArgs e) => _viewModel.HideInFullscreen = MenuHideFullscreen.IsChecked;
    private void ContextAutoCollapse_Click(object sender, RoutedEventArgs e) => _viewModel.AutoCollapseOnDeactivate = MenuAutoCollapse.IsChecked;
    private void ContextStartup_Click(object sender, RoutedEventArgs e) => _viewModel.ToggleStartup();
    private void ContextExit_Click(object sender, RoutedEventArgs e) => Application.Current.Shutdown();
}
