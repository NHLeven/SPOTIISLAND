namespace SpotiIsland.Core.Layout;

public readonly record struct PixelRect(int Left, int Top, int Right, int Bottom)
{
    public int Width => Math.Max(0, Right - Left);
    public int Height => Math.Max(0, Bottom - Top);
}

public readonly record struct WindowPlacementResult(int LeftPx, int TopPx, bool IsCentered);

public static class MonitorPlacementMath
{
    public static WindowPlacementResult ComputeTopCenterPx(
        PixelRect workAreaPx,
        double windowWidthDip,
        double dpiScaleX,
        double dpiScaleY,
        double topMarginDip = 4.0)
    {
        var safeScaleX = dpiScaleX > 0.1 ? dpiScaleX : 1.0;
        var safeScaleY = dpiScaleY > 0.1 ? dpiScaleY : 1.0;

        var winWidthPx = (int)Math.Round(windowWidthDip * safeScaleX);
        var leftPx = workAreaPx.Left + ((workAreaPx.Width - winWidthPx) / 2);
        var topPx = workAreaPx.Top + (int)Math.Round(topMarginDip * safeScaleY);

        return new WindowPlacementResult(leftPx, topPx, IsCentered: true);
    }

    public static WindowPlacementResult ComputeSnapOrClampPx(
        PixelRect currentWindowPx,
        PixelRect workAreaPx,
        double windowWidthDip,
        double dpiScaleX,
        double dpiScaleY,
        double snapThresholdDip = 36.0,
        double topSnapThresholdDip = 28.0,
        double topMarginDip = 4.0)
    {
        var safeScaleX = dpiScaleX > 0.1 ? dpiScaleX : 1.0;
        var safeScaleY = dpiScaleY > 0.1 ? dpiScaleY : 1.0;

        var centered = ComputeTopCenterPx(workAreaPx, windowWidthDip, safeScaleX, safeScaleY, topMarginDip);

        var snapDxPx = snapThresholdDip * safeScaleX;
        var snapDyPx = topSnapThresholdDip * safeScaleY;

        if (Math.Abs(currentWindowPx.Left - centered.LeftPx) <= snapDxPx &&
            Math.Abs(currentWindowPx.Top - centered.TopPx) <= snapDyPx)
        {
            return centered;
        }

        var winWidthPx = currentWindowPx.Width > 0
            ? currentWindowPx.Width
            : (int)Math.Round(windowWidthDip * safeScaleX);

        var xPadPx = (int)Math.Round(80.0 * safeScaleX);
        var yTopPadPx = (int)Math.Round(8.0 * safeScaleY);
        var yBottomPadPx = (int)Math.Round(80.0 * safeScaleY);

        var minLeft = workAreaPx.Left - xPadPx;
        var maxLeft = workAreaPx.Right - winWidthPx + xPadPx;
        if (maxLeft < minLeft)
        {
            maxLeft = minLeft;
        }

        var minTop = workAreaPx.Top - yTopPadPx;
        var maxTop = workAreaPx.Bottom - yBottomPadPx;
        if (maxTop < minTop)
        {
            maxTop = minTop;
        }

        var clampedLeft = Math.Clamp(currentWindowPx.Left, minLeft, maxLeft);
        var clampedTop = Math.Clamp(currentWindowPx.Top, minTop, maxTop);

        return new WindowPlacementResult(clampedLeft, clampedTop, IsCentered: false);
    }
}
