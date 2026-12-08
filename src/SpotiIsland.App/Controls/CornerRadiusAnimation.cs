using System.Windows;
using System.Windows.Media.Animation;

namespace SpotiIsland.App.Controls;

public sealed class CornerRadiusAnimation : AnimationTimeline
{
    public static readonly DependencyProperty FromProperty = DependencyProperty.Register(
        nameof(From),
        typeof(CornerRadius?),
        typeof(CornerRadiusAnimation));

    public static readonly DependencyProperty ToProperty = DependencyProperty.Register(
        nameof(To),
        typeof(CornerRadius?),
        typeof(CornerRadiusAnimation));

    public static readonly DependencyProperty EasingFunctionProperty = DependencyProperty.Register(
        nameof(EasingFunction),
        typeof(IEasingFunction),
        typeof(CornerRadiusAnimation));

    public CornerRadius? From
    {
        get => (CornerRadius?)GetValue(FromProperty);
        set => SetValue(FromProperty, value);
    }

    public CornerRadius? To
    {
        get => (CornerRadius?)GetValue(ToProperty);
        set => SetValue(ToProperty, value);
    }

    public IEasingFunction? EasingFunction
    {
        get => (IEasingFunction?)GetValue(EasingFunctionProperty);
        set => SetValue(EasingFunctionProperty, value);
    }

    public override Type TargetPropertyType => typeof(CornerRadius);

    protected override Freezable CreateInstanceCore() => new CornerRadiusAnimation();

    public override object GetCurrentValue(
        object defaultOriginValue,
        object defaultDestinationValue,
        AnimationClock animationClock)
    {
        var progress = animationClock.CurrentProgress ?? 0.0;
        if (EasingFunction is not null)
        {
            progress = EasingFunction.Ease(progress);
        }

        var fromVal = From ?? (defaultOriginValue is CornerRadius crFrom ? crFrom : new CornerRadius(0));
        var toVal = To ?? (defaultDestinationValue is CornerRadius crTo ? crTo : new CornerRadius(0));

        return new CornerRadius(
            Lerp(fromVal.TopLeft, toVal.TopLeft, progress),
            Lerp(fromVal.TopRight, toVal.TopRight, progress),
            Lerp(fromVal.BottomRight, toVal.BottomRight, progress),
            Lerp(fromVal.BottomLeft, toVal.BottomLeft, progress));
    }

    private static double Lerp(double a, double b, double t) => a + ((b - a) * t);
}
