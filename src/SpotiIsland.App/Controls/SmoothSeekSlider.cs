using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;

namespace SpotiIsland.App.Controls;

public sealed class SmoothSeekSlider : Slider
{
    private bool _isDraggingTrack;
    private bool _isDraggingThumb;

    public event Action? SeekStarted;
    public event Action<double>? SeekPreviewChanged;
    public event Action<double>? SeekCommitted;

    static SmoothSeekSlider()
    {
        DefaultStyleKeyProperty.OverrideMetadata(
            typeof(SmoothSeekSlider),
            new FrameworkPropertyMetadata(typeof(Slider)));
    }

    public SmoothSeekSlider()
    {
        IsMoveToPointEnabled = true;
        AddHandler(Thumb.DragStartedEvent, new DragStartedEventHandler(OnThumbDragStarted));
        AddHandler(Thumb.DragDeltaEvent, new DragDeltaEventHandler(OnThumbDragDelta));
        AddHandler(Thumb.DragCompletedEvent, new DragCompletedEventHandler(OnThumbDragCompleted));
    }

    protected override void OnPreviewMouseLeftButtonDown(MouseButtonEventArgs e)
    {
        base.OnPreviewMouseLeftButtonDown(e);

        if (e.OriginalSource is DependencyObject source && FindAncestor<Thumb>(source) is not null)
        {
            return;
        }

        Focus();
        _isDraggingTrack = true;
        CaptureMouse();
        SeekStarted?.Invoke();
        UpdateValueFromMouse(e.GetPosition(this));
        SeekPreviewChanged?.Invoke(Value);
        e.Handled = true;
    }

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        if (_isDraggingTrack && e.LeftButton == MouseButtonState.Pressed)
        {
            UpdateValueFromMouse(e.GetPosition(this));
            SeekPreviewChanged?.Invoke(Value);
        }
    }

    protected override void OnMouseLeftButtonUp(MouseButtonEventArgs e)
    {
        base.OnMouseLeftButtonUp(e);
        if (_isDraggingTrack)
        {
            UpdateValueFromMouse(e.GetPosition(this));
            _isDraggingTrack = false;
            if (IsMouseCaptured)
            {
                ReleaseMouseCapture();
            }
            SeekCommitted?.Invoke(Value);
            e.Handled = true;
        }
    }

    protected override void OnLostMouseCapture(MouseEventArgs e)
    {
        base.OnLostMouseCapture(e);
        if (_isDraggingTrack)
        {
            _isDraggingTrack = false;
            SeekCommitted?.Invoke(Value);
        }
    }

    private void OnThumbDragStarted(object sender, DragStartedEventArgs e)
    {
        _isDraggingThumb = true;
        SeekStarted?.Invoke();
    }

    private void OnThumbDragDelta(object sender, DragDeltaEventArgs e)
    {
        if (_isDraggingThumb)
        {
            SeekPreviewChanged?.Invoke(Value);
        }
    }

    private void OnThumbDragCompleted(object sender, DragCompletedEventArgs e)
    {
        if (_isDraggingThumb)
        {
            _isDraggingThumb = false;
            SeekCommitted?.Invoke(Value);
        }
    }

    private void UpdateValueFromMouse(Point point)
    {
        if (ActualWidth <= 0 || Maximum <= Minimum)
        {
            return;
        }

        var ratio = Math.Clamp(point.X / ActualWidth, 0.0, 1.0);
        Value = Minimum + (ratio * (Maximum - Minimum));
    }

    private static T? FindAncestor<T>(DependencyObject current) where T : DependencyObject
    {
        var node = current;
        while (node is not null)
        {
            if (node is T typed)
            {
                return typed;
            }

            if (node is Visual || node is System.Windows.Media.Media3D.Visual3D)
            {
                node = VisualTreeHelper.GetParent(node) ?? LogicalTreeHelper.GetParent(node);
            }
            else if (node is ContentElement contentElement)
            {
                node = ContentOperations.GetParent(contentElement) ?? LogicalTreeHelper.GetParent(contentElement);
            }
            else
            {
                node = LogicalTreeHelper.GetParent(node);
            }
        }
        return null;
    }
}
