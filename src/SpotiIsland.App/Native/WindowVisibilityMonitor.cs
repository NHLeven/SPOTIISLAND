using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;

namespace SpotiIsland.App.Native;

public enum IslandDisplayMode
{
    Normal,
    HiddenBySpotify,
    FullscreenTucked,
    FullscreenHoverVisible
}

public static class WindowVisibilityMonitor
{
    private const int GWL_EXSTYLE = -20;
    private const int WS_EX_TOOLWINDOW = 0x00000080;
    private const uint GW_HWNDPREV = 3;
    private const uint MONITOR_DEFAULTTONEAREST = 0x00000002;
    private const int DWMWA_EXTENDED_FRAME_BOUNDS = 9;
    private const int DWMWA_CLOAKED = 14;
    private const int QUNS_RUNNING_D3D_FULL_SCREEN = 3;

    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;

        public int Width => Right - Left;
        public int Height => Bottom - Top;

        public bool Contains(int x, int y) =>
            x >= Left && x < Right && y >= Top && y < Bottom;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    private struct MONITORINFO
    {
        public int cbSize;
        public RECT rcMonitor;
        public RECT rcWork;
        public uint dwFlags;
    }

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern IntPtr GetWindow(IntPtr hWnd, uint uCmd);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool IsIconic(IntPtr hWnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    private static extern int GetWindowLong(IntPtr hWnd, int nIndex);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassNameW(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);

    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromPoint(POINT pt, uint dwFlags);

    [DllImport("user32.dll", CharSet = CharSet.Auto)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFO lpmi);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetCursorPos(out POINT lpPoint);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out RECT pvAttribute, int cbAttribute);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out int pvAttribute, int cbAttribute);

    [DllImport("shell32.dll")]
    private static extern int SHQueryUserNotificationState(out int pquns);

    private static long _lastHoverActiveUtcMs;
    private static long _lastProcessQueryUtcMs;
    private static HashSet<uint> _cachedSpotifyPids = new();

    public static IslandDisplayMode EvaluateDisplayMode(
        IntPtr selfHwnd,
        Rect islandRectPx,
        bool hideWhenSpotifyVisible,
        bool hideInFullscreen,
        bool isExpanded,
        bool wasFullscreenHoverVisible)
    {
        if (hideWhenSpotifyVisible && IsSpotifyVisibleOnScreen(selfHwnd))
        {
            return IslandDisplayMode.HiddenBySpotify;
        }

        if (hideInFullscreen && IsForegroundFullscreenOnSameMonitor(selfHwnd, islandRectPx, out var monitorRect))
        {
            if (isExpanded)
            {
                _lastHoverActiveUtcMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                return IslandDisplayMode.FullscreenHoverVisible;
            }

            if (GetCursorPos(out var cursor))
            {
                var islandCenterX = (int)Math.Round(islandRectPx.Left + (islandRectPx.Width * 0.5));
                var inTopEdgeTrigger = cursor.Y <= monitorRect.Top + 6 &&
                                       cursor.X >= islandCenterX - 135 &&
                                       cursor.X <= islandCenterX + 135;

                var inVisibleIsland = wasFullscreenHoverVisible &&
                                      cursor.X >= islandRectPx.Left - 18 &&
                                      cursor.X <= islandRectPx.Right + 18 &&
                                      cursor.Y >= monitorRect.Top &&
                                      cursor.Y <= islandRectPx.Bottom + 18;

                var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                if (inTopEdgeTrigger || inVisibleIsland)
                {
                    _lastHoverActiveUtcMs = now;
                    return IslandDisplayMode.FullscreenHoverVisible;
                }

                if (wasFullscreenHoverVisible && (now - _lastHoverActiveUtcMs) < 650)
                {
                    return IslandDisplayMode.FullscreenHoverVisible;
                }
            }

            return IslandDisplayMode.FullscreenTucked;
        }

        return IslandDisplayMode.Normal;
    }

    public static bool IsSpotifyVisibleOnScreen(IntPtr selfHwnd)
    {
        var pids = GetSpotifyPidsCached();
        if (pids.Count == 0)
        {
            return false;
        }

        var fg = GetForegroundWindow();
        if (fg != IntPtr.Zero && !IsIconic(fg) && IsWindowVisible(fg) && !IsCloaked(fg))
        {
            GetWindowThreadProcessId(fg, out var fgPid);
            if (pids.Contains(fgPid))
            {
                return true;
            }
        }

        var foundUnoccluded = false;
        EnumWindows((hWnd, _) =>
        {
            if (hWnd == selfHwnd || !IsWindowVisible(hWnd) || IsIconic(hWnd) || IsCloaked(hWnd))
            {
                return true;
            }

            GetWindowThreadProcessId(hWnd, out var pid);
            if (!pids.Contains(pid))
            {
                return true;
            }

            var exStyle = GetWindowLong(hWnd, GWL_EXSTYLE);
            if ((exStyle & WS_EX_TOOLWINDOW) != 0)
            {
                return true;
            }

            if (!TryGetBounds(hWnd, out var rect) || rect.Width < 300 || rect.Height < 200)
            {
                return true;
            }

            var centerX = rect.Left + (rect.Width / 2);
            var centerY = rect.Top + (rect.Height / 2);
            var topBarY = rect.Top + Math.Min(48, rect.Height / 4);

            if (!IsPointOccludedAbove(hWnd, selfHwnd, centerX, centerY) ||
                !IsPointOccludedAbove(hWnd, selfHwnd, centerX, topBarY))
            {
                foundUnoccluded = true;
                return false;
            }

            return true;
        }, IntPtr.Zero);

        return foundUnoccluded;
    }

    private static bool IsForegroundFullscreenOnSameMonitor(IntPtr selfHwnd, Rect islandRectPx, out RECT monitorRect)
    {
        monitorRect = default;

        var islandCenter = new POINT
        {
            X = (int)Math.Round(islandRectPx.Left + (islandRectPx.Width * 0.5)),
            Y = (int)Math.Round(islandRectPx.Top + 16)
        };
        var islandMonitor = MonitorFromPoint(islandCenter, MONITOR_DEFAULTTONEAREST);
        if (islandMonitor == IntPtr.Zero)
        {
            return false;
        }

        var monInfo = new MONITORINFO { cbSize = Marshal.SizeOf<MONITORINFO>() };
        if (!GetMonitorInfo(islandMonitor, ref monInfo))
        {
            return false;
        }
        monitorRect = monInfo.rcMonitor;

        var fg = GetForegroundWindow();
        if (fg == IntPtr.Zero || fg == selfHwnd || IsIconic(fg) || !IsWindowVisible(fg) || IsCloaked(fg))
        {
            return false;
        }

        var className = GetWindowClassName(fg);
        if (className is "Progman" or "WorkerW" or "Shell_TrayWnd" or "Shell_SecondaryTrayWnd")
        {
            return false;
        }

        var fgMonitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if (fgMonitor != islandMonitor)
        {
            return false;
        }

        if (SHQueryUserNotificationState(out var qState) == 0 && qState == QUNS_RUNNING_D3D_FULL_SCREEN)
        {
            return true;
        }

        if (!TryGetBounds(fg, out var fgRect))
        {
            return false;
        }

        return fgRect.Left <= monitorRect.Left + 2 &&
               fgRect.Top <= monitorRect.Top + 2 &&
               fgRect.Right >= monitorRect.Right - 2 &&
               fgRect.Bottom >= monitorRect.Bottom - 2;
    }

    private static bool IsPointOccludedAbove(IntPtr targetHwnd, IntPtr selfHwnd, int x, int y)
    {
        var cursor = GetWindow(targetHwnd, GW_HWNDPREV);
        while (cursor != IntPtr.Zero)
        {
            if (cursor != selfHwnd &&
                IsWindowVisible(cursor) &&
                !IsIconic(cursor) &&
                !IsCloaked(cursor))
            {
                var exStyle = GetWindowLong(cursor, GWL_EXSTYLE);
                if ((exStyle & WS_EX_TOOLWINDOW) == 0 &&
                    TryGetBounds(cursor, out var r) &&
                    r.Width > 0 &&
                    r.Height > 0 &&
                    r.Contains(x, y))
                {
                    return true;
                }
            }

            cursor = GetWindow(cursor, GW_HWNDPREV);
        }

        return false;
    }

    private static HashSet<uint> GetSpotifyPidsCached()
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        if (now - _lastProcessQueryUtcMs < 600)
        {
            return _cachedSpotifyPids;
        }

        var pids = new HashSet<uint>();
        try
        {
            foreach (var proc in Process.GetProcessesByName("Spotify"))
            {
                try
                {
                    pids.Add((uint)proc.Id);
                }
                finally
                {
                    proc.Dispose();
                }
            }
        }
        catch
        {
            // Ignore transient process enumeration errors.
        }

        _cachedSpotifyPids = pids;
        _lastProcessQueryUtcMs = now;
        return pids;
    }

    private static bool TryGetBounds(IntPtr hWnd, out RECT rect)
    {
        if (DwmGetWindowAttribute(hWnd, DWMWA_EXTENDED_FRAME_BOUNDS, out rect, Marshal.SizeOf<RECT>()) == 0)
        {
            return true;
        }

        return GetWindowRect(hWnd, out rect);
    }

    private static bool IsCloaked(IntPtr hWnd) =>
        DwmGetWindowAttribute(hWnd, DWMWA_CLOAKED, out int cloaked, sizeof(int)) == 0 && cloaked != 0;

    private static string GetWindowClassName(IntPtr hWnd)
    {
        var sb = new StringBuilder(64);
        _ = GetClassNameW(hWnd, sb, sb.Capacity);
        return sb.ToString();
    }
}
