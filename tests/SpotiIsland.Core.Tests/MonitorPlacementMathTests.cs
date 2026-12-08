using SpotiIsland.Core.Layout;

namespace SpotiIsland.Core.Tests;

public class MonitorPlacementMathTests
{
    [Fact]
    public void ComputeTopCenterPx_CentersCleanlyOnSingleStandardMonitor()
    {
        var workArea = new PixelRect(0, 0, 1920, 1032);
        var res = MonitorPlacementMath.ComputeTopCenterPx(workArea, windowWidthDip: 488, dpiScaleX: 1.0, dpiScaleY: 1.0);

        Assert.True(res.IsCentered);
        Assert.Equal((1920 - 488) / 2, res.LeftPx);
        Assert.Equal(4, res.TopPx);
    }

    [Fact]
    public void ComputeTopCenterPx_HandlesHighDpiLaptopAndMixedExternalMonitors()
    {
        // High-DPI 150% laptop screen (1920x1040 physical): window is 488 * 1.5 = 732 physical px wide
        var laptopWorkArea = new PixelRect(0, 0, 1920, 1040);
        var laptopRes = MonitorPlacementMath.ComputeTopCenterPx(laptopWorkArea, 488, 1.5, 1.5);
        Assert.Equal((1920 - 732) / 2, laptopRes.LeftPx);
        Assert.Equal(6, laptopRes.TopPx);

        // External 2560x1440 @ 100% placed to the right of laptop
        var rightExternal = new PixelRect(1920, 0, 1920 + 2560, 1392);
        var rightRes = MonitorPlacementMath.ComputeTopCenterPx(rightExternal, 488, 1.0, 1.0);
        Assert.Equal(1920 + ((2560 - 488) / 2), rightRes.LeftPx);
        Assert.Equal(4, rightRes.TopPx);

        // External 1920x1080 @ 100% placed to the left (negative X)
        var leftExternal = new PixelRect(-1920, 0, 0, 1032);
        var leftRes = MonitorPlacementMath.ComputeTopCenterPx(leftExternal, 488, 1.0, 1.0);
        Assert.Equal(-1920 + ((1920 - 488) / 2), leftRes.LeftPx);
    }

    [Fact]
    public void ComputeSnapOrClampPx_SnapsNearTopCenterAndClampsOffscreenMonitorWindows()
    {
        var workArea = new PixelRect(0, 0, 2560, 1392);

        // Within snap tolerance (~20px off center 975): snaps to exact center and sets IsCentered = true
        var nearCenter = new PixelRect(995, 12, 995 + 610, 12 + 560); // 488 * 1.25 = 610 px
        var snapped = MonitorPlacementMath.ComputeSnapOrClampPx(nearCenter, workArea, 488, 1.25, 1.25);
        Assert.True(snapped.IsCentered);
        Assert.Equal((2560 - 610) / 2, snapped.LeftPx);
        Assert.Equal(5, snapped.TopPx);

        // Far dragged or left stranded on disconnected monitor X=3400: clamps inside valid monitor
        var offscreen = new PixelRect(3400, 1600, 3400 + 610, 1600 + 560);
        var clamped = MonitorPlacementMath.ComputeSnapOrClampPx(offscreen, workArea, 488, 1.25, 1.25);
        Assert.False(clamped.IsCentered);
        Assert.True(clamped.LeftPx <= 2560 - 610 + 100);
        Assert.True(clamped.TopPx <= 1392 - 100);
    }
}
