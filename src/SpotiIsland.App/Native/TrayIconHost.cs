using System.Runtime.InteropServices;
using System.Windows.Interop;

namespace SpotiIsland.App.Native;

public sealed class TrayIconHost : IDisposable
{
    private const int WM_APP = 0x8000;
    private const int WM_TRAYICON = WM_APP + 1;
    private const int WM_COMMAND = 0x0111;
    private const int WM_NULL = 0x0000;
    private const int WM_LBUTTONUP = 0x0202;
    private const int WM_LBUTTONDBLCLK = 0x0203;
    private const int WM_RBUTTONUP = 0x0205;

    private const uint NIM_ADD = 0x00000000;
    private const uint NIM_MODIFY = 0x00000001;
    private const uint NIM_DELETE = 0x00000002;
    private const uint NIF_MESSAGE = 0x00000001;
    private const uint NIF_ICON = 0x00000002;
    private const uint NIF_TIP = 0x00000004;

    private const uint MF_STRING = 0x00000000;
    private const uint MF_SEPARATOR = 0x00000800;
    private const uint MF_CHECKED = 0x00000008;
    private const uint MF_UNCHECKED = 0x00000000;
    private const uint TPM_RIGHTBUTTON = 0x0002;
    private const uint TPM_RETURNCMD = 0x0100;

    private const int CMD_TOGGLE_EXPAND = 1001;
    private const int CMD_OPEN_SPOTIFY = 1002;
    private const int CMD_SNAP_CENTER = 1003;
    private const int CMD_REPAIR_BRIDGE = 1004;
    private const int CMD_TOGGLE_TRANSLATION = 1005;
    private const int CMD_TOGGLE_HIDE_SPOTIFY = 1006;
    private const int CMD_TOGGLE_HIDE_FULLSCREEN = 1007;
    private const int CMD_TOGGLE_AUTO_COLLAPSE = 1008;
    private const int CMD_TOGGLE_STARTUP = 1009;
    private const int CMD_EXIT = 1010;

    private static readonly IntPtr IDI_APPLICATION = new(32512);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct NOTIFYICONDATA
    {
        public uint cbSize;
        public IntPtr hWnd;
        public uint uID;
        public uint uFlags;
        public uint uCallbackMessage;
        public IntPtr hIcon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
        public string szTip;
        public uint dwState;
        public uint dwStateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)]
        public string szInfo;
        public uint uTimeoutOrVersion;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)]
        public string szInfoTitle;
        public uint dwInfoFlags;
        public Guid guidItem;
        public IntPtr hBalloonIcon;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct BITMAPINFOHEADER
    {
        public uint biSize;
        public int biWidth;
        public int biHeight;
        public ushort biPlanes;
        public ushort biBitCount;
        public uint biCompression;
        public uint biSizeImage;
        public int biXPelsPerMeter;
        public int biYPelsPerMeter;
        public uint biClrUsed;
        public uint biClrImportant;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ICONINFO
    {
        [MarshalAs(UnmanagedType.Bool)]
        public bool fIcon;
        public int xHotspot;
        public int yHotspot;
        public IntPtr hbmMask;
        public IntPtr hbmColor;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool Shell_NotifyIconW(uint dwMessage, ref NOTIFYICONDATA lpData);

    [DllImport("user32.dll")]
    private static extern IntPtr CreatePopupMenu();

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AppendMenuW(IntPtr hMenu, uint uFlags, UIntPtr uIDNewItem, string? lpNewItem);

    [DllImport("user32.dll")]
    private static extern uint TrackPopupMenuEx(IntPtr hmenu, uint fuFlags, int x, int y, IntPtr hwnd, IntPtr lptpm);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyMenu(IntPtr hMenu);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern IntPtr LoadIconW(IntPtr hInstance, IntPtr lpIconName);

    [DllImport("user32.dll")]
    private static extern IntPtr CreateIconIndirect(ref ICONINFO piconinfo);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyIcon(IntPtr hIcon);

    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateDIBSection(IntPtr hdc, ref BITMAPINFOHEADER pbmi, uint usage, out IntPtr ppvBits, IntPtr hSection, uint offset);

    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateBitmap(int nWidth, int nHeight, uint nPlanes, uint nBitCount, IntPtr lpBits);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DeleteObject(IntPtr hObject);

    private readonly HwndSource _hwndSource;
    private readonly IntPtr _hIcon;
    private readonly bool _ownsIcon;
    private bool _disposed;

    public TrayIconHost()
    {
        var parameters = new HwndSourceParameters("SpotiIslandTrayHost")
        {
            Width = 0,
            Height = 0,
            WindowStyle = 0
        };
        _hwndSource = new HwndSource(parameters);
        _hwndSource.AddHook(WndProc);

        _hIcon = CreateDynamicIslandTrayIcon(out _ownsIcon);
        if (_hIcon == IntPtr.Zero)
        {
            _hIcon = LoadIconW(IntPtr.Zero, IDI_APPLICATION);
            _ownsIcon = false;
        }

        var nid = CreateNotifyIconData("SpotiIsland - Đang chờ Spotify");
        Shell_NotifyIconW(NIM_ADD, ref nid);
    }

    public Func<bool>? IsTranslationEnabled { get; set; }
    public Func<bool>? IsHideWhenSpotifyVisibleEnabled { get; set; }
    public Func<bool>? IsHideInFullscreenEnabled { get; set; }
    public Func<bool>? IsAutoCollapseEnabled { get; set; }
    public Func<bool>? IsStartupEnabled { get; set; }

    public event Action? ToggleExpandRequested;
    public event Action? OpenSpotifyRequested;
    public event Action? SnapTopCenterRequested;
    public event Action? RepairBridgeRequested;
    public event Action? ToggleTranslationRequested;
    public event Action? ToggleHideWhenSpotifyVisibleRequested;
    public event Action? ToggleHideInFullscreenRequested;
    public event Action? ToggleAutoCollapseRequested;
    public event Action? ToggleStartupRequested;
    public event Action? ExitRequested;

    public void UpdateTooltip(string text)
    {
        if (_disposed) return;
        var nid = CreateNotifyIconData(text);
        Shell_NotifyIconW(NIM_MODIFY, ref nid);
    }

    private NOTIFYICONDATA CreateNotifyIconData(string tooltip)
    {
        var safeTip = string.IsNullOrEmpty(tooltip) ? "SpotiIsland" : tooltip;
        if (safeTip.Length > 127)
        {
            safeTip = safeTip[..127];
        }

        return new NOTIFYICONDATA
        {
            cbSize = (uint)Marshal.SizeOf<NOTIFYICONDATA>(),
            hWnd = _hwndSource.Handle,
            uID = 1,
            uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage = WM_TRAYICON,
            hIcon = _hIcon,
            szTip = safeTip,
            szInfo = string.Empty,
            szInfoTitle = string.Empty
        };
    }

    private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == WM_TRAYICON)
        {
            var eventId = lParam.ToInt64() & 0xFFFF;
            switch (eventId)
            {
                case WM_LBUTTONUP:
                    ToggleExpandRequested?.Invoke();
                    handled = true;
                    break;
                case WM_LBUTTONDBLCLK:
                    OpenSpotifyRequested?.Invoke();
                    handled = true;
                    break;
                case WM_RBUTTONUP:
                    ShowContextMenu();
                    handled = true;
                    break;
            }
        }
        else if (msg == WM_COMMAND)
        {
            var cmdId = wParam.ToInt64() & 0xFFFF;
            HandleMenuCommand((int)cmdId);
            handled = true;
        }

        return IntPtr.Zero;
    }

    private void ShowContextMenu()
    {
        var hMenu = CreatePopupMenu();
        if (hMenu == IntPtr.Zero) return;

        try
        {
            AppendMenuW(hMenu, MF_STRING, new UIntPtr(CMD_TOGGLE_EXPAND), "Mở rộng / Thu gọn Island");
            AppendMenuW(hMenu, MF_STRING, new UIntPtr(CMD_OPEN_SPOTIFY), "Mở Spotify");
            AppendMenuW(hMenu, MF_STRING, new UIntPtr(CMD_SNAP_CENTER), "Đưa về giữa đỉnh màn hình");
            AppendMenuW(hMenu, MF_STRING, new UIntPtr(CMD_REPAIR_BRIDGE), "Cài / Sửa kết nối Spotify (Spicetify)");
            AppendMenuW(hMenu, MF_SEPARATOR, UIntPtr.Zero, null);

            var transFlag = MF_STRING | ((IsTranslationEnabled?.Invoke() ?? false) ? MF_CHECKED : MF_UNCHECKED);
            var hideSpotifyFlag = MF_STRING | ((IsHideWhenSpotifyVisibleEnabled?.Invoke() ?? true) ? MF_CHECKED : MF_UNCHECKED);
            var hideFsFlag = MF_STRING | ((IsHideInFullscreenEnabled?.Invoke() ?? true) ? MF_CHECKED : MF_UNCHECKED);
            var autoCollapseFlag = MF_STRING | ((IsAutoCollapseEnabled?.Invoke() ?? false) ? MF_CHECKED : MF_UNCHECKED);
            var startupFlag = MF_STRING | ((IsStartupEnabled?.Invoke() ?? false) ? MF_CHECKED : MF_UNCHECKED);

            AppendMenuW(hMenu, transFlag, new UIntPtr(CMD_TOGGLE_TRANSLATION), "Dịch lời bài hát (Tiếng Việt)");
            AppendMenuW(hMenu, hideSpotifyFlag, new UIntPtr(CMD_TOGGLE_HIDE_SPOTIFY), "Tự ẩn khi Spotify hiện trên màn hình");
            AppendMenuW(hMenu, hideFsFlag, new UIntPtr(CMD_TOGGLE_HIDE_FULLSCREEN), "Ẩn lên trên khi mở app toàn màn hình");
            AppendMenuW(hMenu, autoCollapseFlag, new UIntPtr(CMD_TOGGLE_AUTO_COLLAPSE), "Tự thu gọn khi bấm ra ngoài");
            AppendMenuW(hMenu, startupFlag, new UIntPtr(CMD_TOGGLE_STARTUP), "Khởi động cùng Windows");
            AppendMenuW(hMenu, MF_SEPARATOR, UIntPtr.Zero, null);
            AppendMenuW(hMenu, MF_STRING, new UIntPtr(CMD_EXIT), "Thoát");

            Win32Interop.GetCursorPos(out var pt);
            SetForegroundWindow(_hwndSource.Handle);
            var cmd = TrackPopupMenuEx(hMenu, TPM_RIGHTBUTTON | TPM_RETURNCMD, pt.X, pt.Y, _hwndSource.Handle, IntPtr.Zero);
            PostMessageW(_hwndSource.Handle, WM_NULL, IntPtr.Zero, IntPtr.Zero);

            if (cmd != 0)
            {
                HandleMenuCommand((int)cmd);
            }
        }
        finally
        {
            DestroyMenu(hMenu);
        }
    }

    private void HandleMenuCommand(int cmdId)
    {
        switch (cmdId)
        {
            case CMD_TOGGLE_EXPAND:
                ToggleExpandRequested?.Invoke();
                break;
            case CMD_OPEN_SPOTIFY:
                OpenSpotifyRequested?.Invoke();
                break;
            case CMD_SNAP_CENTER:
                SnapTopCenterRequested?.Invoke();
                break;
            case CMD_REPAIR_BRIDGE:
                RepairBridgeRequested?.Invoke();
                break;
            case CMD_TOGGLE_TRANSLATION:
                ToggleTranslationRequested?.Invoke();
                break;
            case CMD_TOGGLE_HIDE_SPOTIFY:
                ToggleHideWhenSpotifyVisibleRequested?.Invoke();
                break;
            case CMD_TOGGLE_HIDE_FULLSCREEN:
                ToggleHideInFullscreenRequested?.Invoke();
                break;
            case CMD_TOGGLE_AUTO_COLLAPSE:
                ToggleAutoCollapseRequested?.Invoke();
                break;
            case CMD_TOGGLE_STARTUP:
                ToggleStartupRequested?.Invoke();
                break;
            case CMD_EXIT:
                ExitRequested?.Invoke();
                break;
        }
    }

    private static IntPtr CreateDynamicIslandTrayIcon(out bool ownsIcon)
    {
        ownsIcon = false;
        const int size = 32;
        var bmi = new BITMAPINFOHEADER
        {
            biSize = (uint)Marshal.SizeOf<BITMAPINFOHEADER>(),
            biWidth = size,
            biHeight = -size,
            biPlanes = 1,
            biBitCount = 32,
            biCompression = 0
        };

        var colorBitmap = CreateDIBSection(IntPtr.Zero, ref bmi, 0, out var bitsPtr, IntPtr.Zero, 0);
        if (colorBitmap == IntPtr.Zero || bitsPtr == IntPtr.Zero)
        {
            return IntPtr.Zero;
        }

        var maskBitmap = CreateBitmap(size, size, 1, 1, IntPtr.Zero);
        if (maskBitmap == IntPtr.Zero)
        {
            DeleteObject(colorBitmap);
            return IntPtr.Zero;
        }

        try
        {
            var pixels = new int[size * size];
            for (var y = 0; y < size; y++)
            {
                for (var x = 0; x < size; x++)
                {
                    var nx = (x - 15.5) / 14.0;
                    var ny = (y - 15.5) / 14.0;
                    var squircle = Math.Pow(Math.Abs(nx), 4.0) + Math.Pow(Math.Abs(ny), 4.0);
                    if (squircle > 1.0)
                    {
                        pixels[(y * size) + x] = 0x00000000;
                        continue;
                    }

                    // Draw pill silhouette and Spotify-green center dot/bars
                    var pillDx = Math.Abs(x - 15.5);
                    var pillDy = Math.Abs(y - 15.5);
                    if (pillDx <= 10.5 && pillDy <= 5.5)
                    {
                        var distDot = Math.Sqrt(Math.Pow(x - 10.5, 2) + Math.Pow(y - 15.5, 2));
                        if (distDot <= 2.6)
                        {
                            pixels[(y * size) + x] = unchecked((int)0xFF1DB954);
                        }
                        else if ((x is 16 or 17) && Math.Abs(y - 15.5) <= 2.5)
                        {
                            pixels[(y * size) + x] = unchecked((int)0xFF1DB954);
                        }
                        else if ((x is 20 or 21) && Math.Abs(y - 15.5) <= 1.8)
                        {
                            pixels[(y * size) + x] = unchecked((int)0xFF28E06B);
                        }
                        else
                        {
                            pixels[(y * size) + x] = unchecked((int)0xFF0A0A0E);
                        }
                    }
                    else
                    {
                        pixels[(y * size) + x] = unchecked((int)0xFF1A1B24);
                    }
                }
            }

            Marshal.Copy(pixels, 0, bitsPtr, pixels.Length);

            var iconInfo = new ICONINFO
            {
                fIcon = true,
                xHotspot = 0,
                yHotspot = 0,
                hbmMask = maskBitmap,
                hbmColor = colorBitmap
            };

            var hIcon = CreateIconIndirect(ref iconInfo);
            if (hIcon != IntPtr.Zero)
            {
                ownsIcon = true;
            }
            return hIcon;
        }
        finally
        {
            DeleteObject(colorBitmap);
            DeleteObject(maskBitmap);
        }
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;

        var nid = new NOTIFYICONDATA
        {
            cbSize = (uint)Marshal.SizeOf<NOTIFYICONDATA>(),
            hWnd = _hwndSource.Handle,
            uID = 1,
            szTip = string.Empty,
            szInfo = string.Empty,
            szInfoTitle = string.Empty
        };
        Shell_NotifyIconW(NIM_DELETE, ref nid);

        if (_ownsIcon && _hIcon != IntPtr.Zero)
        {
            DestroyIcon(_hIcon);
        }

        _hwndSource.RemoveHook(WndProc);
        _hwndSource.Dispose();
    }
}
