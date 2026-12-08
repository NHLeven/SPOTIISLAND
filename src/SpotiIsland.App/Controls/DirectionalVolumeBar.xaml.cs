using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace SpotiIsland.App.Controls;

public partial class DirectionalVolumeBar : UserControl
{
    private const double KnobDiameter = 26.0;
    private const double TrackPad = 0.0;
    private const double GlideDurationMs = 170.0;
    private const double StepClickDelta = 0.08;
    private const double StepHoldDelta = 0.05;

    public static readonly DependencyProperty VolumeProperty = DependencyProperty.Register(
        nameof(Volume),
        typeof(double),
        typeof(DirectionalVolumeBar),
        new PropertyMetadata(1.0, OnVolumeChanged));

    public static readonly DependencyProperty IsMutedProperty = DependencyProperty.Register(
        nameof(IsMuted),
        typeof(bool),
        typeof(DirectionalVolumeBar),
        new PropertyMetadata(false, OnMuteChanged));

    public static readonly DependencyProperty AccentBrushProperty = DependencyProperty.Register(
        nameof(AccentBrush),
        typeof(Brush),
        typeof(DirectionalVolumeBar),
        new PropertyMetadata(new SolidColorBrush(Color.FromRgb(0x1D, 0xB9, 0x54))));

    private readonly DispatcherTimer _stepRepeatTimer;
    private int _stepDirection;
    private int _stepTickCount;

    private double _visualVolume = 1.0;
    private double _glideFrom;
    private double _glideTo;
    private long _glideStartUtcMs;
    private bool _isGliding;
    private bool _isPointerDown;
    private bool _startedOnKnob;
    private bool _didDrag;
    private double _pointerDownX;

    public DirectionalVolumeBar()
    {
        InitializeComponent();

        _stepRepeatTimer = new DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(130)
        };
        _stepRepeatTimer.Tick += OnStepRepeatTick;

        Unloaded += (_, _) =>
        {
            StopGlide();
            StopStepRepeat();
        };
    }

    public event Action<double, bool>? VolumeChanged;
    public event Action? MuteToggled;

    public double Volume
    {
        get => (double)GetValue(VolumeProperty);
        set => SetValue(VolumeProperty, value);
    }

    public bool IsMuted
    {
        get => (bool)GetValue(IsMutedProperty);
        set => SetValue(IsMutedProperty, value);
    }

    public Brush AccentBrush
    {
        get => (Brush)GetValue(AccentBrushProperty);
        set => SetValue(AccentBrushProperty, value);
    }

    private static void OnVolumeChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is DirectionalVolumeBar bar && !bar._isPointerDown && !bar._isGliding)
        {
            bar._visualVolume = Math.Clamp((double)e.NewValue, 0.0, 1.0);
            bar.UpdateVisualLayout();
        }
    }

    private static void OnMuteChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is DirectionalVolumeBar bar)
        {
            bar.UpdateMuteVisual();
        }
    }

    private void TrackSurface_SizeChanged(object sender, SizeChangedEventArgs e) => UpdateVisualLayout();

    private void MinusButton_Down(object sender, MouseButtonEventArgs e)
    {
        BeginStepButton(MinusButton, -1);
        e.Handled = true;
    }

    private void PlusButton_Down(object sender, MouseButtonEventArgs e)
    {
        BeginStepButton(PlusButton, 1);
        e.Handled = true;
    }

    private void BeginStepButton(IInputElement target, int direction)
    {
        _stepDirection = direction;
        _stepTickCount = 0;

        var baseVol = _isGliding ? _glideTo : _visualVolume;
        var next = Math.Clamp(baseVol + (direction * StepClickDelta), 0.0, 1.0);
        StartGlide(next);

        Mouse.Capture(target);
        _stepRepeatTimer.Start();
    }

    private void StepButton_Up(object sender, MouseButtonEventArgs e)
    {
        StopStepRepeat();
        if (Mouse.Captured is not null)
        {
            Mouse.Capture(null);
        }
        e.Handled = true;
    }

    private void StepButton_LostCapture(object sender, MouseEventArgs e) => StopStepRepeat();

    private void OnStepRepeatTick(object? sender, EventArgs e)
    {
        if (_stepDirection == 0 || Mouse.LeftButton != MouseButtonState.Pressed)
        {
            StopStepRepeat();
            return;
        }

        _stepTickCount++;
        if (_stepTickCount < 2)
        {
            return;
        }

        var baseVol = _isGliding ? _glideTo : _visualVolume;
        var next = Math.Clamp(baseVol + (_stepDirection * StepHoldDelta), 0.0, 1.0);
        StartGlide(next);
    }

    private void StopStepRepeat()
    {
        _stepDirection = 0;
        _stepTickCount = 0;
        if (_stepRepeatTimer.IsEnabled)
        {
            _stepRepeatTimer.Stop();
        }
    }

    private void TrackSurface_PreviewMouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        StopStepRepeat();

        var pos = e.GetPosition(TrackSurface);
        var knobCenterX = GetKnobCenterX(_visualVolume);

        _isPointerDown = true;
        _didDrag = false;
        _pointerDownX = pos.X;
        _startedOnKnob = Math.Abs(pos.X - knobCenterX) <= 15.0;

        TrackSurface.CaptureMouse();

        if (!_startedOnKnob)
        {
            var targetVol = PointToVolume(pos.X);
            StartGlide(targetVol);
        }

        e.Handled = true;
    }

    private void TrackSurface_PreviewMouseMove(object sender, MouseEventArgs e)
    {
        if (!_isPointerDown || e.LeftButton != MouseButtonState.Pressed)
        {
            return;
        }

        var pos = e.GetPosition(TrackSurface);
        if (!_didDrag && Math.Abs(pos.X - _pointerDownX) > 4.0)
        {
            _didDrag = true;
            StopGlide();
        }

        if (_didDrag)
        {
            _visualVolume = PointToVolume(pos.X);
            UpdateVisualLayout();
            VolumeChanged?.Invoke(_visualVolume, false);
        }
    }

    private void TrackSurface_PreviewMouseLeftButtonUp(object sender, MouseButtonEventArgs e)
    {
        if (!_isPointerDown)
        {
            return;
        }

        var wasKnobClick = _startedOnKnob && !_didDrag;
        var wasDrag = _didDrag;

        _isPointerDown = false;
        _didDrag = false;
        _startedOnKnob = false;

        if (TrackSurface.IsMouseCaptured)
        {
            TrackSurface.ReleaseMouseCapture();
        }

        if (wasKnobClick)
        {
            MuteToggled?.Invoke();
        }
        else if (wasDrag)
        {
            VolumeChanged?.Invoke(_visualVolume, true);
        }

        e.Handled = true;
    }

    private void TrackSurface_LostMouseCapture(object sender, MouseEventArgs e)
    {
        if (_isPointerDown)
        {
            var wasDrag = _didDrag;
            _isPointerDown = false;
            _didDrag = false;
            _startedOnKnob = false;
            if (wasDrag)
            {
                VolumeChanged?.Invoke(_visualVolume, true);
            }
        }
    }

    private void Bar_MouseWheel(object sender, MouseWheelEventArgs e)
    {
        var baseVol = _isGliding ? _glideTo : _visualVolume;
        var next = Math.Clamp(baseVol + (e.Delta > 0 ? 0.05 : -0.05), 0.0, 1.0);
        StartGlide(next);
        e.Handled = true;
    }

    private void StartGlide(double targetVol)
    {
        _glideFrom = _visualVolume;
        _glideTo = Math.Clamp(targetVol, 0.0, 1.0);
        _glideStartUtcMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

        if (Math.Abs(_glideTo - _glideFrom) < 0.004)
        {
            _visualVolume = _glideTo;
            UpdateVisualLayout();
            VolumeChanged?.Invoke(_visualVolume, true);
            return;
        }

        if (!_isGliding)
        {
            _isGliding = true;
            CompositionTarget.Rendering += OnGlideFrame;
        }
    }

    private void StopGlide()
    {
        if (_isGliding)
        {
            _isGliding = false;
            CompositionTarget.Rendering -= OnGlideFrame;
        }
    }

    private void OnGlideFrame(object? sender, EventArgs e)
    {
        if (!_isGliding)
        {
            return;
        }

        var elapsed = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() - _glideStartUtcMs;
        var t = Math.Clamp(elapsed / GlideDurationMs, 0.0, 1.0);
        var eased = 1.0 - Math.Pow(1.0 - t, 3.0);

        _visualVolume = _glideFrom + ((_glideTo - _glideFrom) * eased);
        UpdateVisualLayout();

        var finished = t >= 1.0;
        VolumeChanged?.Invoke(_visualVolume, finished);

        if (finished)
        {
            StopGlide();
        }
    }

    private double GetTravelWidth() =>
        Math.Max(1.0, TrackSurface.ActualWidth - (TrackPad * 2) - KnobDiameter);

    private double GetKnobCenterX(double vol) =>
        TrackPad + (Math.Clamp(vol, 0.0, 1.0) * GetTravelWidth()) + (KnobDiameter * 0.5);

    private double PointToVolume(double x)
    {
        var travel = GetTravelWidth();
        var clamped = Math.Clamp(x - TrackPad - (KnobDiameter * 0.5), 0.0, travel);
        return Math.Clamp(clamped / travel, 0.0, 1.0);
    }

    private void UpdateVisualLayout()
    {
        if (TrackSurface.ActualWidth <= 0)
        {
            return;
        }

        var travel = GetTravelWidth();
        var knobLeft = TrackPad + (_visualVolume * travel);
        KnobTranslate.X = knobLeft;
        FillBar.Width = Math.Clamp(knobLeft + (KnobDiameter * 0.5), 0.0, TrackSurface.ActualWidth);
        TrackSurface.ToolTip = $"Âm lượng: {(int)Math.Round(_visualVolume * 100.0)}% · Bấm vào thanh để chỉnh · Bấm nút loa để tắt/bật tiếng";
        UpdateMuteVisual();
    }

    private void UpdateMuteVisual()
    {
        var showMuted = IsMuted || _visualVolume <= 0.005;
        IconSound.Visibility = showMuted ? Visibility.Collapsed : Visibility.Visible;
        IconMuted.Visibility = showMuted ? Visibility.Visible : Visibility.Collapsed;
    }
}
