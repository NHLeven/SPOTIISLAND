using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;

namespace SpotiIsland.App.Native;

public static class SpotifyWindowActivator
{
    private const int SW_SHOW = 5;
    private const int SW_RESTORE = 9;
    private const int GWL_EXSTYLE = -20;
    private const int WS_EX_TOOLWINDOW = 0x00000080;

    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    private struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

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

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool BringWindowToTop(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, [MarshalAs(UnmanagedType.Bool)] bool fAttach);

    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();

    public static bool FocusOrLaunchSpotify()
    {
        try
        {
            var spotifyPids = new HashSet<uint>();
            foreach (var proc in Process.GetProcessesByName("Spotify"))
            {
                try
                {
                    spotifyPids.Add((uint)proc.Id);
                }
                finally
                {
                    proc.Dispose();
                }
            }

            if (spotifyPids.Count > 0)
            {
                var mainHwnd = FindSpotifyMainWindow(spotifyPids);
                if (mainHwnd != IntPtr.Zero)
                {
                    BringWindowToForeground(mainHwnd);
                    return true;
                }
            }

            // Fallback: Spotify is closed or minimized completely to the system tray without a visible top-level window.
            var appDataExe = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
                "Spotify",
                "Spotify.exe");

            if (File.Exists(appDataExe))
            {
                Process.Start(new ProcessStartInfo(appDataExe) { UseShellExecute = true });
                return true;
            }

            Process.Start(new ProcessStartInfo("spotify:") { UseShellExecute = true });
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static IntPtr FindSpotifyMainWindow(HashSet<uint> spotifyPids)
    {
        IntPtr bestVisible = IntPtr.Zero;
        IntPtr bestIconic = IntPtr.Zero;

        EnumWindows((hWnd, _) =>
        {
            GetWindowThreadProcessId(hWnd, out var pid);
            if (!spotifyPids.Contains(pid))
            {
                return true;
            }

            var exStyle = GetWindowLong(hWnd, GWL_EXSTYLE);
            if ((exStyle & WS_EX_TOOLWINDOW) != 0)
            {
                return true;
            }

            if (IsIconic(hWnd))
            {
                if (bestIconic == IntPtr.Zero)
                {
                    bestIconic = hWnd;
                }
                return true;
            }

            if (!IsWindowVisible(hWnd))
            {
                return true;
            }

            if (GetWindowRect(hWnd, out var rect))
            {
                var width = rect.Right - rect.Left;
                var height = rect.Bottom - rect.Top;
                if (width >= 200 && height >= 200)
                {
                    bestVisible = hWnd;
                    return false;
                }
            }

            return true;
        }, IntPtr.Zero);

        return bestVisible != IntPtr.Zero ? bestVisible : bestIconic;
    }

    private static void BringWindowToForeground(IntPtr hWnd)
    {
        if (IsIconic(hWnd))
        {
            ShowWindow(hWnd, SW_RESTORE);
        }
        else
        {
            ShowWindow(hWnd, SW_SHOW);
        }

        var foregroundHwnd = GetForegroundWindow();
        var currentThread = GetCurrentThreadId();
        var foregroundThread = foregroundHwnd != IntPtr.Zero
            ? GetWindowThreadProcessId(foregroundHwnd, out _)
            : 0;
        var targetThread = GetWindowThreadProcessId(hWnd, out _);

        var attachedForeground = false;
        var attachedTarget = false;

        try
        {
            if (foregroundThread != 0 && foregroundThread != currentThread)
            {
                attachedForeground = AttachThreadInput(currentThread, foregroundThread, true);
            }

            if (targetThread != 0 && targetThread != currentThread)
            {
                attachedTarget = AttachThreadInput(currentThread, targetThread, true);
            }

            BringWindowToTop(hWnd);
            SetForegroundWindow(hWnd);
        }
        finally
        {
            if (attachedTarget)
            {
                AttachThreadInput(currentThread, targetThread, false);
            }

            if (attachedForeground)
            {
                AttachThreadInput(currentThread, foregroundThread, false);
            }
        }
    }
}
