using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using SpotiIsland.Core.Layout;

namespace SpotiIsland.App.Native;

public readonly record struct MonitorWorkAreaInfo(
    PixelRect WorkAreaPx,
    double DpiScaleX,
    double DpiScaleY);

public static class Win32Interop
{
    private const int GWL_EXSTYLE = -20;
    private const int WS_EX_TOOLWINDOW = 0x00000080;
    private const int WS_EX_NOACTIVATE = 0x08000000;
    private const uint MONITOR_DEFAULTTOPRIMARY = 0x00000001;
    private const uint MONITOR_DEFAULTTONEAREST = 0x00000002;
    private const int MDT_EFFECTIVE_DPI = 0;

    private const uint SWP_NOSIZE = 0x0001;
    private const uint SWP_NOZORDER = 0x0004;
    private const uint SWP_NOACTIVATE = 0x0010;

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    private struct MONITORINFO
    {
        public int cbSize;
        public RECT rcMonitor;
        public RECT rcWork;
        public uint dwFlags;
    }

    [DllImport("user32.dll", EntryPoint = "GetWindowLong")]
    private static extern int GetWindowLong32(IntPtr hWnd, int nIndex);

    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtr")]
    private static extern IntPtr GetWindowLongPtr64(IntPtr hWnd, int nIndex);

    [DllImport("user32.dll", EntryPoint = "SetWindowLong")]
    private static extern int SetWindowLong32(IntPtr hWnd, int nIndex, int dwNewLong);

    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtr")]
    private static extern IntPtr SetWindowLongPtr64(IntPtr hWnd, int nIndex, IntPtr dwNewLong);

    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromPoint(POINT pt, uint dwFlags);

    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);

    [DllImport("user32.dll", CharSet = CharSet.Auto)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFO lpmi);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetWindowPos(
        IntPtr hWnd,
        IntPtr hWndInsertAfter,
        int x,
        int y,
        int cx,
        int cy,
        uint uFlags);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool GetCursorPos(out POINT lpPoint);

    [DllImport("shcore.dll")]
    private static extern int GetDpiForMonitor(
        IntPtr hmonitor,
        int dpiType,
        out uint dpiX,
        out uint dpiY);

    public static void ApplyToolWindowStyle(Window window, bool noActivate = false)
    {
        var hwnd = new WindowInteropHelper(window).Handle;
        if (hwnd == IntPtr.Zero)
        {
            return;
        }

        var exStyle = GetWindowLongPtr(hwnd, GWL_EXSTYLE).ToInt64();
        exStyle |= WS_EX_TOOLWINDOW;
        if (noActivate)
        {
            exStyle |= WS_EX_NOACTIVATE;
        }

        SetWindowLongPtr(hwnd, GWL_EXSTYLE, new IntPtr(exStyle));
    }

    public static MonitorWorkAreaInfo GetMonitorWorkAreaPx(IntPtr hwnd, bool usePrimaryMonitor)
    {
        var hMonitor = usePrimaryMonitor
            ? MonitorFromPoint(new POINT { X = 0, Y = 0 }, MONITOR_DEFAULTTOPRIMARY)
            : (hwnd != IntPtr.Zero
                ? MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
                : MonitorFromPoint(new POINT { X = 0, Y = 0 }, MONITOR_DEFAULTTOPRIMARY));

        var info = new MONITORINFO { cbSize = Marshal.SizeOf<MONITORINFO>() };
        if (hMonitor != IntPtr.Zero && GetMonitorInfo(hMonitor, ref info))
        {
            var (scaleX, scaleY) = GetMonitorDpiScale(hMonitor);
            var rect = new PixelRect(info.rcWork.Left, info.rcWork.Top, info.rcWork.Right, info.rcWork.Bottom);
            return new MonitorWorkAreaInfo(rect, scaleX, scaleY);
        }

        var primaryDip = SystemParameters.WorkArea;
        return new MonitorWorkAreaInfo(
            new PixelRect((int)primaryDip.Left, (int)primaryDip.Top, (int)primaryDip.Right, (int)primaryDip.Bottom),
            1.0,
            1.0);
    }

    public static PixelRect? GetWindowRectPx(IntPtr hwnd)
    {
        if (hwnd == IntPtr.Zero || !GetWindowRect(hwnd, out var rect))
        {
            return null;
        }

        return new PixelRect(rect.Left, rect.Top, rect.Right, rect.Bottom);
    }

    public static bool MoveWindowPx(IntPtr hwnd, int leftPx, int topPx)
    {
        if (hwnd == IntPtr.Zero)
        {
            return false;
        }

        return SetWindowPos(hwnd, IntPtr.Zero, leftPx, topPx, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }

    public static Rect GetWorkAreaDip(Visual visual, Point? referenceScreenDip = null)
    {
        var source = PresentationSource.FromVisual(visual);
        var toDevice = source?.CompositionTarget?.TransformToDevice ?? Matrix.Identity;

        POINT probePt;
        if (referenceScreenDip.HasValue)
        {
            var devicePt = toDevice.Transform(referenceScreenDip.Value);
            probePt = new POINT { X = (int)Math.Round(devicePt.X), Y = (int)Math.Round(devicePt.Y) };
        }
        else if (!GetCursorPos(out probePt))
        {
            probePt = new POINT { X = 0, Y = 0 };
        }

        var hMonitor = MonitorFromPoint(probePt, MONITOR_DEFAULTTONEAREST);
        var info = new MONITORINFO { cbSize = Marshal.SizeOf<MONITORINFO>() };

        if (hMonitor != IntPtr.Zero && GetMonitorInfo(hMonitor, ref info))
        {
            var (scaleX, scaleY) = GetMonitorDpiScale(hMonitor);
            return new Rect(
                info.rcWork.Left / scaleX,
                info.rcWork.Top / scaleY,
                (info.rcWork.Right - info.rcWork.Left) / scaleX,
                (info.rcWork.Bottom - info.rcWork.Top) / scaleY);
        }

        return SystemParameters.WorkArea;
    }

    public static Rect GetMonitorBoundsDip(Visual visual, Point referenceScreenDip)
    {
        var source = PresentationSource.FromVisual(visual);
        var toDevice = source?.CompositionTarget?.TransformToDevice ?? Matrix.Identity;

        var devicePt = toDevice.Transform(referenceScreenDip);
        var probePt = new POINT { X = (int)Math.Round(devicePt.X), Y = (int)Math.Round(devicePt.Y) };

        var hMonitor = MonitorFromPoint(probePt, MONITOR_DEFAULTTONEAREST);
        var info = new MONITORINFO { cbSize = Marshal.SizeOf<MONITORINFO>() };

        if (hMonitor != IntPtr.Zero && GetMonitorInfo(hMonitor, ref info))
        {
            var (scaleX, scaleY) = GetMonitorDpiScale(hMonitor);
            return new Rect(
                info.rcMonitor.Left / scaleX,
                info.rcMonitor.Top / scaleY,
                (info.rcMonitor.Right - info.rcMonitor.Left) / scaleX,
                (info.rcMonitor.Bottom - info.rcMonitor.Top) / scaleY);
        }

        return new Rect(0, 0, SystemParameters.PrimaryScreenWidth, SystemParameters.PrimaryScreenHeight);
    }

    private static (double ScaleX, double ScaleY) GetMonitorDpiScale(IntPtr hMonitor)
    {
        try
        {
            if (GetDpiForMonitor(hMonitor, MDT_EFFECTIVE_DPI, out var dpiX, out var dpiY) == 0 &&
                dpiX > 0 && dpiY > 0)
            {
                return (dpiX / 96.0, dpiY / 96.0);
            }
        }
        catch
        {
            // Fallback to 96 DPI if shcore.dll is unavailable.
        }

        return (1.0, 1.0);
    }

    private static IntPtr GetWindowLongPtr(IntPtr hWnd, int nIndex) =>
        IntPtr.Size == 8 ? GetWindowLongPtr64(hWnd, nIndex) : new IntPtr(GetWindowLong32(hWnd, nIndex));

    private static IntPtr SetWindowLongPtr(IntPtr hWnd, int nIndex, IntPtr dwNewLong) =>
        IntPtr.Size == 8 ? SetWindowLongPtr64(hWnd, nIndex, dwNewLong) : new IntPtr(SetWindowLong32(hWnd, nIndex, dwNewLong.ToInt32()));
}
