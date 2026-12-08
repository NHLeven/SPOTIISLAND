using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Media;
using System.Windows.Shapes;

namespace SpotiIsland.App.Controls;

public partial class EqualizerBars : UserControl
{
    public const int BarCount = 16;

    public static readonly DependencyProperty IsPlayingProperty = DependencyProperty.Register(
        nameof(IsPlaying),
        typeof(bool),
        typeof(EqualizerBars),
        new PropertyMetadata(false, OnIsPlayingChanged));

    public static readonly DependencyProperty BarBrushProperty = DependencyProperty.Register(
        nameof(BarBrush),
        typeof(Brush),
        typeof(EqualizerBars),
        new PropertyMetadata(new SolidColorBrush(Color.FromRgb(0x1D, 0xB9, 0x54))));

    private readonly ScaleTransform[] _scales = new ScaleTransform[BarCount];

    public EqualizerBars()
    {
        InitializeComponent();
        BuildBars();
        SetRestingBars();
    }

    public bool IsPlaying
    {
        get => (bool)GetValue(IsPlayingProperty);
        set => SetValue(IsPlayingProperty, value);
    }

    public Brush BarBrush
    {
        get => (Brush)GetValue(BarBrushProperty);
        set => SetValue(BarBrushProperty, value);
    }

    public void SetLiveLevels(ReadOnlySpan<double> levels)
    {
        if (levels.IsEmpty)
        {
            SetRestingBars();
            return;
        }

        for (var i = 0; i < BarCount; i++)
        {
            var srcIndex = Math.Clamp((i * levels.Length) / BarCount, 0, levels.Length - 1);
            var lvl = Math.Clamp(levels[srcIndex], 0.0, 1.0);
            _scales[i].ScaleY = 0.16 + (0.84 * lvl);
        }
    }

    private void BuildBars()
    {
        BarsPanel.Children.Clear();

        for (var i = 0; i < BarCount; i++)
        {
            var scale = new ScaleTransform(1.0, 0.18);
            _scales[i] = scale;

            // Slight luminance taper toward outer ends for an atmospheric light-bar curve
            var distFromCenter = Math.Abs(i - ((BarCount - 1) / 2.0)) / (BarCount / 2.0);
            var opacity = 1.0 - (distFromCenter * 0.28);

            var rect = new Rectangle
            {
                Width = 2.8,
                Height = 18,
                RadiusX = 1.4,
                RadiusY = 1.4,
                Opacity = opacity,
                Margin = i == BarCount - 1 ? new Thickness(0) : new Thickness(0, 0, 3.2, 0),
                RenderTransformOrigin = new Point(0.5, 0.5),
                RenderTransform = scale
            };
            rect.SetBinding(Shape.FillProperty, new Binding(nameof(BarBrush)) { Source = this });
            BarsPanel.Children.Add(rect);
        }
    }

    private static void OnIsPlayingChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is EqualizerBars bars && e.NewValue is false)
        {
            bars.SetRestingBars();
        }
    }

    private void SetRestingBars()
    {
        for (var i = 0; i < BarCount; i++)
        {
            var distFromCenter = Math.Abs(i - ((BarCount - 1) / 2.0)) / (BarCount / 2.0);
            _scales[i].ScaleY = 0.15 + ((1.0 - distFromCenter) * 0.10);
        }
    }
}
