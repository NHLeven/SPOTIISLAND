using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using SpotiIsland.Core.Lyrics;
using SpotiIsland.Core.Models;

namespace SpotiIsland.App.Controls;

public sealed class KaraokeLineControl : ContentControl
{
    private static readonly Color BrightWhite = Color.FromArgb(0xFF, 0xFF, 0xFF, 0xFF);
    private static readonly Color DimMainColor = Color.FromArgb(0x5A, 0xFF, 0xFF, 0xFF);
    private static readonly Color BrightTranslation = Color.FromArgb(0xF2, 0xC6, 0xF7, 0xD8);
    private static readonly Color DimTranslationColor = Color.FromArgb(0x4C, 0xB8, 0xEE, 0xCC);

    private static readonly Brush BrightMainBrush = CreateFrozenBrush(BrightWhite);
    private static readonly Brush DimMainBrush = CreateFrozenBrush(DimMainColor);
    private static readonly Brush BrightTransBrush = CreateFrozenBrush(BrightTranslation);
    private static readonly Brush DimTransBrush = CreateFrozenBrush(DimTranslationColor);
    private static readonly Brush PastMainBrush = CreateFrozenBrush(Color.FromArgb(0x56, 0xFF, 0xFF, 0xFF));
    private static readonly Brush UpcomingMainBrush = CreateFrozenBrush(Color.FromArgb(0x8E, 0xFF, 0xFF, 0xFF));
    private static readonly Brush PastTransBrush = CreateFrozenBrush(Color.FromArgb(0x44, 0xB8, 0xEE, 0xCC));
    private static readonly Brush UpcomingTransBrush = CreateFrozenBrush(Color.FromArgb(0x74, 0xB8, 0xEE, 0xCC));

    public static readonly DependencyProperty WordsSourceProperty = DependencyProperty.Register(
        nameof(WordsSource),
        typeof(IReadOnlyList<LyricWord>),
        typeof(KaraokeLineControl),
        new PropertyMetadata(null, OnLayoutInputsChanged));

    public static readonly DependencyProperty PlainTextProperty = DependencyProperty.Register(
        nameof(PlainText),
        typeof(string),
        typeof(KaraokeLineControl),
        new PropertyMetadata(string.Empty, OnLayoutInputsChanged));

    public static readonly DependencyProperty CurrentPositionMsProperty = DependencyProperty.Register(
        nameof(CurrentPositionMs),
        typeof(long),
        typeof(KaraokeLineControl),
        new PropertyMetadata(0L, OnTimingChanged));

    public static readonly DependencyProperty ActiveLineProgressProperty = DependencyProperty.Register(
        nameof(ActiveLineProgress),
        typeof(double),
        typeof(KaraokeLineControl),
        new PropertyMetadata(0.0, OnTimingChanged));

    public static readonly DependencyProperty HasExplicitWordTimingsProperty = DependencyProperty.Register(
        nameof(HasExplicitWordTimings),
        typeof(bool),
        typeof(KaraokeLineControl),
        new PropertyMetadata(false, OnLayoutInputsChanged));

    public static readonly DependencyProperty IsLineActiveProperty = DependencyProperty.Register(
        nameof(IsLineActive),
        typeof(bool),
        typeof(KaraokeLineControl),
        new PropertyMetadata(false, OnLayoutInputsChanged));

    public static readonly DependencyProperty IsLinePastProperty = DependencyProperty.Register(
        nameof(IsLinePast),
        typeof(bool),
        typeof(KaraokeLineControl),
        new PropertyMetadata(false, OnVisualStateChanged));

    public static readonly DependencyProperty IsTranslationStyleProperty = DependencyProperty.Register(
        nameof(IsTranslationStyle),
        typeof(bool),
        typeof(KaraokeLineControl),
        new PropertyMetadata(false, OnLayoutInputsChanged));

    private readonly TextBlock _textBlock;
    private readonly List<WordRunEntry> _wordRuns = new();

    public KaraokeLineControl()
    {
        Focusable = false;
        IsTabStop = false;
        HorizontalContentAlignment = HorizontalAlignment.Stretch;

        _textBlock = new TextBlock
        {
            TextAlignment = TextAlignment.Center,
            TextWrapping = TextWrapping.Wrap,
            HorizontalAlignment = HorizontalAlignment.Stretch
        };
        _textBlock.Loaded += (_, _) =>
        {
            if (IsLineActive)
            {
                UpdateWordSweeps();
            }
        };
        _textBlock.SizeChanged += (_, _) =>
        {
            if (IsLineActive)
            {
                UpdateWordSweeps();
            }
        };

        Content = _textBlock;
    }

    public IReadOnlyList<LyricWord>? WordsSource
    {
        get => (IReadOnlyList<LyricWord>?)GetValue(WordsSourceProperty);
        set => SetValue(WordsSourceProperty, value);
    }

    public string? PlainText
    {
        get => (string?)GetValue(PlainTextProperty);
        set => SetValue(PlainTextProperty, value);
    }

    public long CurrentPositionMs
    {
        get => (long)GetValue(CurrentPositionMsProperty);
        set => SetValue(CurrentPositionMsProperty, value);
    }

    public double ActiveLineProgress
    {
        get => (double)GetValue(ActiveLineProgressProperty);
        set => SetValue(ActiveLineProgressProperty, value);
    }

    public bool HasExplicitWordTimings
    {
        get => (bool)GetValue(HasExplicitWordTimingsProperty);
        set => SetValue(HasExplicitWordTimingsProperty, value);
    }

    public bool IsLineActive
    {
        get => (bool)GetValue(IsLineActiveProperty);
        set => SetValue(IsLineActiveProperty, value);
    }

    public bool IsLinePast
    {
        get => (bool)GetValue(IsLinePastProperty);
        set => SetValue(IsLinePastProperty, value);
    }

    public bool IsTranslationStyle
    {
        get => (bool)GetValue(IsTranslationStyleProperty);
        set => SetValue(IsTranslationStyleProperty, value);
    }

    private static void OnLayoutInputsChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is KaraokeLineControl ctrl)
        {
            ctrl.RebuildContent();
        }
    }

    private static void OnVisualStateChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is KaraokeLineControl ctrl)
        {
            ctrl.UpdateInactiveAppearance();
        }
    }

    private static void OnTimingChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is KaraokeLineControl ctrl && ctrl.IsLineActive)
        {
            ctrl.UpdateWordSweeps();
        }
    }

    private void RebuildContent()
    {
        _wordRuns.Clear();
        _textBlock.Inlines.Clear();

        var isTrans = IsTranslationStyle;
        if (IsLineActive)
        {
            _textBlock.FontSize = isTrans ? 12.0 : 14.5;
            _textBlock.FontWeight = isTrans ? FontWeights.Medium : FontWeights.Bold;
            _textBlock.LineHeight = isTrans ? 16.5 : 20.0;

            var dimBrush = isTrans ? DimTransBrush : DimMainBrush;
            var words = WordsSource;
            if (words is { Count: > 0 })
            {
                var firstStart = words[0].StartTimeMs;
                var lastEnd = Math.Max(firstStart + 1, words[^1].EndTimeMs);
                var totalSpan = (double)(lastEnd - firstStart);

                for (var i = 0; i < words.Count; i++)
                {
                    var w = words[i];
                    var normStart = Math.Clamp((w.StartTimeMs - firstStart) / totalSpan, 0.0, 1.0);
                    var normEnd = Math.Clamp((w.EndTimeMs - firstStart) / totalSpan, normStart + 0.0001, 1.0);
                    if (i == words.Count - 1)
                    {
                        normEnd = 1.0;
                    }

                    var run = new Run(w.Text) { Foreground = dimBrush };
                    _textBlock.Inlines.Add(run);
                    _wordRuns.Add(new WordRunEntry(run, w, normStart, normEnd));
                }

                UpdateWordSweeps();
                return;
            }

            _textBlock.Text = PlainText ?? string.Empty;
            _textBlock.Foreground = isTrans ? BrightTransBrush : BrightMainBrush;
            return;
        }

        _textBlock.FontSize = isTrans ? 11.0 : 13.0;
        _textBlock.FontWeight = FontWeights.Medium;
        _textBlock.LineHeight = isTrans ? 15.0 : 18.0;
        _textBlock.Text = PlainText ?? string.Empty;
        UpdateInactiveAppearance();
    }

    private void UpdateInactiveAppearance()
    {
        if (IsLineActive)
        {
            return;
        }

        if (IsTranslationStyle)
        {
            _textBlock.Foreground = IsLinePast ? PastTransBrush : UpcomingTransBrush;
        }
        else
        {
            _textBlock.Foreground = IsLinePast ? PastMainBrush : UpcomingMainBrush;
        }
    }

    private void UpdateWordSweeps()
    {
        if (_wordRuns.Count == 0)
        {
            return;
        }

        var isTrans = IsTranslationStyle;
        var useExplicit = HasExplicitWordTimings && !isTrans;
        var positionMs = CurrentPositionMs;
        var lineProgress = Math.Clamp(ActiveLineProgress, 0.0, 1.0);

        var dimColor = isTrans ? DimTranslationColor : DimMainColor;
        var brightColor = isTrans ? BrightTranslation : BrightWhite;
        var dimBrush = isTrans ? DimTransBrush : DimMainBrush;
        var brightBrush = isTrans ? BrightTransBrush : BrightMainBrush;

        const double edgeSoftness = 0.16;

        for (var i = 0; i < _wordRuns.Count; i++)
        {
            var entry = _wordRuns[i];
            var progress = useExplicit
                ? LyricWordTimingEngine.ComputeWordProgress(entry.Word, positionMs)
                : Math.Clamp((lineProgress - entry.NormStart) / Math.Max(0.0001, entry.NormEnd - entry.NormStart), 0.0, 1.0);

            if (progress <= 0.001)
            {
                if (!ReferenceEquals(entry.Run.Foreground, dimBrush))
                {
                    entry.Run.Foreground = dimBrush;
                }
            }
            else if (progress >= 0.999)
            {
                if (!ReferenceEquals(entry.Run.Foreground, brightBrush))
                {
                    entry.Run.Foreground = brightBrush;
                }
            }
            else if (TryGetRunHorizontalBounds(entry.Run, out var leftX, out var rightX))
            {
                var sweep = entry.EnsureSweepBrush(brightColor, dimColor);
                sweep.StartPoint = new Point(leftX, 0);
                sweep.EndPoint = new Point(rightX, 0);

                var lead = progress * (1.0 + edgeSoftness);
                entry.StopBright!.Offset = Math.Clamp(lead - edgeSoftness, 0.0, 1.0);
                entry.StopDim!.Offset = Math.Clamp(lead, 0.0, 1.0);

                if (!ReferenceEquals(entry.Run.Foreground, sweep))
                {
                    entry.Run.Foreground = sweep;
                }
            }
            else
            {
                var fallback = entry.EnsureFallbackBrush(dimColor);
                var interpolated = InterpolateColor(dimColor, brightColor, progress);
                if (fallback.Color != interpolated)
                {
                    fallback.Color = interpolated;
                }

                if (!ReferenceEquals(entry.Run.Foreground, fallback))
                {
                    entry.Run.Foreground = fallback;
                }
            }
        }
    }

    private bool TryGetRunHorizontalBounds(Run run, out double leftX, out double rightX)
    {
        leftX = 0;
        rightX = 0;

        if (!_textBlock.IsLoaded || !_textBlock.IsArrangeValid || _textBlock.ActualWidth <= 0)
        {
            return false;
        }

        var text = run.Text;
        var visibleLength = text.TrimEnd().Length;
        if (visibleLength <= 0)
        {
            return false;
        }

        try
        {
            var startPtr = run.ContentStart;
            var trailingTrim = text.Length - visibleLength;
            var endPtr = trailingTrim > 0
                ? (run.ContentEnd.GetPositionAtOffset(-trailingTrim) ?? run.ContentEnd)
                : run.ContentEnd;

            var startRect = startPtr.GetCharacterRect(LogicalDirection.Forward);
            var endRect = endPtr.GetCharacterRect(LogicalDirection.Backward);

            if (startRect.IsEmpty || endRect.IsEmpty)
            {
                return false;
            }

            if (Math.Abs(startRect.Top - endRect.Top) >= 6.0 || endRect.Right <= startRect.Left + 1.0)
            {
                return false;
            }

            leftX = startRect.Left;
            rightX = endRect.Right;
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static Color InterpolateColor(Color from, Color to, double t)
    {
        var clamped = Math.Clamp(t, 0.0, 1.0);
        return Color.FromArgb(
            (byte)Math.Round(from.A + ((to.A - from.A) * clamped)),
            (byte)Math.Round(from.R + ((to.R - from.R) * clamped)),
            (byte)Math.Round(from.G + ((to.G - from.G) * clamped)),
            (byte)Math.Round(from.B + ((to.B - from.B) * clamped)));
    }

    private static SolidColorBrush CreateFrozenBrush(Color color)
    {
        var b = new SolidColorBrush(color);
        b.Freeze();
        return b;
    }

    private sealed class WordRunEntry
    {
        public WordRunEntry(Run run, LyricWord word, double normStart, double normEnd)
        {
            Run = run;
            Word = word;
            NormStart = normStart;
            NormEnd = normEnd;
        }

        public Run Run { get; }
        public LyricWord Word { get; }
        public double NormStart { get; }
        public double NormEnd { get; }
        public LinearGradientBrush? SweepBrush { get; private set; }
        public GradientStop? StopBright { get; private set; }
        public GradientStop? StopDim { get; private set; }
        public SolidColorBrush? FallbackBrush { get; private set; }

        public LinearGradientBrush EnsureSweepBrush(Color brightColor, Color dimColor)
        {
            if (SweepBrush is null)
            {
                StopBright = new GradientStop(brightColor, 0.0);
                StopDim = new GradientStop(dimColor, 0.0);
                SweepBrush = new LinearGradientBrush
                {
                    MappingMode = BrushMappingMode.Absolute,
                    ColorInterpolationMode = ColorInterpolationMode.SRgbLinearInterpolation,
                    GradientStops = new GradientStopCollection { StopBright, StopDim }
                };
            }
            else
            {
                if (StopBright!.Color != brightColor)
                {
                    StopBright.Color = brightColor;
                }
                if (StopDim!.Color != dimColor)
                {
                    StopDim.Color = dimColor;
                }
            }

            return SweepBrush;
        }

        public SolidColorBrush EnsureFallbackBrush(Color initialColor)
        {
            return FallbackBrush ??= new SolidColorBrush(initialColor);
        }
    }
}
