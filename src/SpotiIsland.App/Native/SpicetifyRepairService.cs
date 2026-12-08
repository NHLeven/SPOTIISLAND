using System.Diagnostics;
using System.IO;

namespace SpotiIsland.App.Native;

public static class SpicetifyRepairService
{
    public static bool IsSpotifyProcessRunning()
    {
        var processes = Process.GetProcessesByName("Spotify");
        try
        {
            return processes.Length > 0;
        }
        finally
        {
            foreach (var p in processes)
            {
                p.Dispose();
            }
        }
    }

    public static async Task<(bool Success, string Message)> RepairBridgeAsync(CancellationToken ct = default)
    {
        var spicetifyExe = ResolveSpicetifyExecutable();
        if (spicetifyExe is null)
        {
            return (false, "Không tìm thấy spicetify.exe trên máy.");
        }

        try
        {
            var bridgeSource = FindBundledBridgeFile();
            if (bridgeSource is not null)
            {
                var configDir = await ResolveConfigDirAsync(spicetifyExe, ct).ConfigureAwait(false);
                var extensionsDir = Path.Combine(configDir, "Extensions");
                Directory.CreateDirectory(extensionsDir);
                var destPath = Path.Combine(extensionsDir, "spoti-island-bridge.js");
                File.Copy(bridgeSource, destPath, overwrite: true);
            }

            var cfgExit = await RunHiddenCommandAsync(spicetifyExe, "config extensions spoti-island-bridge.js", ct)
                .ConfigureAwait(false);
            if (cfgExit != 0)
            {
                return (false, $"Lỗi 'spicetify config' (mã {cfgExit}).");
            }

            var applyExit = await RunHiddenCommandAsync(spicetifyExe, "apply", ct).ConfigureAwait(false);
            if (applyExit == 0)
            {
                return (true, "Đã cập nhật & kích hoạt lại Spicetify Bridge!");
            }

            var backupApplyExit = await RunHiddenCommandAsync(spicetifyExe, "backup apply", ct).ConfigureAwait(false);
            if (backupApplyExit == 0)
            {
                return (true, "Đã backup & kích hoạt lại Spicetify Bridge!");
            }

            return (false, "Spicetify apply thất bại. Hãy chạy install-spicetify-bridge.ps1.");
        }
        catch (OperationCanceledException)
        {
            return (false, "Thao tác sửa kết nối bị hủy hoặc quá thời gian.");
        }
        catch (Exception ex)
        {
            return (false, $"Lỗi sửa kết nối: {ex.Message}");
        }
    }

    private static string? ResolveSpicetifyExecutable()
    {
        var localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var userProfile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);

        string[] explicitCandidates =
        [
            Path.Combine(localAppData, "spicetify", "spicetify.exe"),
            Path.Combine(userProfile, "spicetify-cli", "spicetify.exe"),
            Path.Combine(userProfile, ".spicetify", "spicetify.exe")
        ];

        foreach (var path in explicitCandidates)
        {
            if (File.Exists(path))
            {
                return path;
            }
        }

        var pathEnv = Environment.GetEnvironmentVariable("PATH");
        if (!string.IsNullOrWhiteSpace(pathEnv))
        {
            foreach (var segment in pathEnv.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries))
            {
                try
                {
                    var candidate = Path.Combine(segment.Trim(), "spicetify.exe");
                    if (File.Exists(candidate))
                    {
                        return candidate;
                    }
                }
                catch
                {
                    // Ignore malformed PATH entries.
                }
            }
        }

        return null;
    }

    private static string? FindBundledBridgeFile()
    {
        var baseDir = AppContext.BaseDirectory;
        string[] candidates =
        [
            Path.Combine(baseDir, "spoti-island-bridge.js"),
            Path.GetFullPath(Path.Combine(baseDir, "..", "spicetify-extension", "spoti-island-bridge.js")),
            Path.GetFullPath(Path.Combine(baseDir, "..", "..", "..", "spicetify-extension", "spoti-island-bridge.js")),
            Path.GetFullPath(Path.Combine(baseDir, "..", "..", "..", "..", "spicetify-extension", "spoti-island-bridge.js"))
        ];

        foreach (var c in candidates)
        {
            if (File.Exists(c))
            {
                return c;
            }
        }

        return null;
    }

    private static async Task<string> ResolveConfigDirAsync(string spicetifyExe, CancellationToken ct)
    {
        try
        {
            using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
            timeoutCts.CancelAfter(TimeSpan.FromSeconds(5));

            var psi = new ProcessStartInfo
            {
                FileName = spicetifyExe,
                Arguments = "config-dir",
                CreateNoWindow = true,
                UseShellExecute = false,
                RedirectStandardOutput = true,
                RedirectStandardError = true
            };

            using var proc = Process.Start(psi);
            if (proc is not null)
            {
                var stdout = (await proc.StandardOutput.ReadToEndAsync(timeoutCts.Token).ConfigureAwait(false)).Trim();
                await proc.WaitForExitAsync(timeoutCts.Token).ConfigureAwait(false);
                if (proc.ExitCode == 0 && !string.IsNullOrWhiteSpace(stdout))
                {
                    return stdout;
                }
            }
        }
        catch
        {
            // Fallback to %APPDATA%\spicetify
        }

        return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "spicetify");
    }

    private static async Task<int> RunHiddenCommandAsync(string fileName, string arguments, CancellationToken ct)
    {
        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        timeoutCts.CancelAfter(TimeSpan.FromSeconds(30));

        var psi = new ProcessStartInfo
        {
            FileName = fileName,
            Arguments = arguments,
            CreateNoWindow = true,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true
        };

        using var proc = Process.Start(psi);
        if (proc is null)
        {
            return -1;
        }

        _ = proc.StandardOutput.ReadToEndAsync(timeoutCts.Token);
        _ = proc.StandardError.ReadToEndAsync(timeoutCts.Token);
        await proc.WaitForExitAsync(timeoutCts.Token).ConfigureAwait(false);
        return proc.ExitCode;
    }
}
