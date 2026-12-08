using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Media;

namespace SpotiIsland.App.Native;

public sealed class BackdropColorSampler : IDisposable
{
    private const uint SRCCOPY = 0x00CC0020;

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

    [DllImport("user32.dll")]
    private static extern IntPtr GetDC(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateCompatibleDC(IntPtr hdc);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DeleteDC(IntPtr hdc);

    [DllImport("gdi32.dll")]
    private static extern IntPtr SelectObject(IntPtr hdc, IntPtr hgdiobj);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DeleteObject(IntPtr hObject);

    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateDIBSection(
        IntPtr hdc,
        ref BITMAPINFOHEADER pbmi,
        uint usage,
        out IntPtr ppvBits,
        IntPtr hSection,
        uint offset);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool BitBlt(
        IntPtr hdcDest,
        int xDest,
        int yDest,
        int wDest,
        int hDest,
        IntPtr hdcSource,
        int xSrc,
        int ySrc,
        uint rop);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetrics(int nIndex);

    private const int SM_XVIRTUALSCREEN = 76;
    private const int SM_YVIRTUALSCREEN = 77;
    private const int SM_CXVIRTUALSCREEN = 78;
    private const int SM_CYVIRTUALSCREEN = 79;

    private Color _currentSmoothed = Color.FromRgb(18, 20, 28);
    private bool _disposed;

    public Color CurrentColor => _currentSmoothed;

    public Color SampleAroundRect(Rect islandScreenPx)
    {
        if (_disposed || islandScreenPx.Width <= 0 || islandScreenPx.Height <= 0)
        {
            return _currentSmoothed;
        }

        var vLeft = GetSystemMetrics(SM_XVIRTUALSCREEN);
        var vTop = GetSystemMetrics(SM_YVIRTUALSCREEN);
        var vRight = vLeft + Math.Max(1, GetSystemMetrics(SM_CXVIRTUALSCREEN));
        var vBottom = vTop + Math.Max(1, GetSystemMetrics(SM_CYVIRTUALSCREEN));

        Span<(int X, int Y)> points =
        [
            ((int)Math.Round(islandScreenPx.Left - 8), (int)Math.Round(islandScreenPx.Top + (islandScreenPx.Height * 0.5))),
            ((int)Math.Round(islandScreenPx.Right + 8), (int)Math.Round(islandScreenPx.Top + (islandScreenPx.Height * 0.5))),
            ((int)Math.Round(islandScreenPx.Left + (islandScreenPx.Width * 0.25)), (int)Math.Round(islandScreenPx.Bottom + 8)),
            ((int)Math.Round(islandScreenPx.Left + (islandScreenPx.Width * 0.50)), (int)Math.Round(islandScreenPx.Bottom + 8)),
            ((int)Math.Round(islandScreenPx.Left + (islandScreenPx.Width * 0.75)), (int)Math.Round(islandScreenPx.Bottom + 8)),
            ((int)Math.Round(islandScreenPx.Left + (islandScreenPx.Width * 0.50)), (int)Math.Round(islandScreenPx.Top - 6))
        ];

        var screenDc = GetDC(IntPtr.Zero);
        if (screenDc == IntPtr.Zero)
        {
            return _currentSmoothed;
        }

        var memDc = IntPtr.Zero;
        var dib = IntPtr.Zero;
        var prevObj = IntPtr.Zero;

        try
        {
            memDc = CreateCompatibleDC(screenDc);
            if (memDc == IntPtr.Zero)
            {
                return _currentSmoothed;
            }

            var bmi = new BITMAPINFOHEADER
            {
                biSize = (uint)Marshal.SizeOf<BITMAPINFOHEADER>(),
                biWidth = 1,
                biHeight = -1,
                biPlanes = 1,
                biBitCount = 32,
                biCompression = 0
            };

            dib = CreateDIBSection(memDc, ref bmi, 0, out var bitsPtr, IntPtr.Zero, 0);
            if (dib == IntPtr.Zero || bitsPtr == IntPtr.Zero)
            {
                return _currentSmoothed;
            }

            prevObj = SelectObject(memDc, dib);

            long sumR = 0, sumG = 0, sumB = 0;
            var count = 0;

            for (var i = 0; i < points.Length; i++)
            {
                var px = Math.Clamp(points[i].X, vLeft, vRight - 1);
                var py = Math.Clamp(points[i].Y, vTop, vBottom - 1);

                if (BitBlt(memDc, 0, 0, 1, 1, screenDc, px, py, SRCCOPY))
                {
                    var bgra = Marshal.ReadInt32(bitsPtr);
                    sumB += bgra & 0xFF;
                    sumG += (bgra >> 8) & 0xFF;
                    sumR += (bgra >> 16) & 0xFF;
                    count++;
                }
            }

            if (count > 0)
            {
                var target = Color.FromRgb(
                    (byte)(sumR / count),
                    (byte)(sumG / count),
                    (byte)(sumB / count));

                _currentSmoothed = Color.FromRgb(
                    LerpByte(_currentSmoothed.R, target.R, 0.16),
                    LerpByte(_currentSmoothed.G, target.G, 0.16),
                    LerpByte(_currentSmoothed.B, target.B, 0.16));
            }
        }
        catch
        {
            // Ignore transient GDI/session errors (e.g., locked desktop / UAC screen).
        }
        finally
        {
            if (prevObj != IntPtr.Zero && memDc != IntPtr.Zero)
            {
                SelectObject(memDc, prevObj);
            }
            if (dib != IntPtr.Zero)
            {
                DeleteObject(dib);
            }
            if (memDc != IntPtr.Zero)
            {
                DeleteDC(memDc);
            }
            ReleaseDC(IntPtr.Zero, screenDc);
        }

        return _currentSmoothed;
    }

    private static byte LerpByte(byte from, byte to, double t) =>
        (byte)Math.Clamp((int)Math.Round(from + ((to - from) * t)), 0, 255);

    public void Dispose() => _disposed = true;
}
