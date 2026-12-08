using Microsoft.Win32;

namespace SpotiIsland.App.Services;

public sealed class StartupRegistryService
{
    private const string RunSubKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string ValueName = "SpotiIsland";

    public bool IsEnabled()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunSubKey, writable: false);
            var existing = key?.GetValue(ValueName) as string;
            return !string.IsNullOrWhiteSpace(existing);
        }
        catch
        {
            return false;
        }
    }

    public void RefreshPathIfEnabled()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunSubKey, writable: true);
            if (key is null)
            {
                return;
            }

            var existing = key.GetValue(ValueName) as string;
            if (string.IsNullOrWhiteSpace(existing))
            {
                return;
            }

            var exePath = Environment.ProcessPath;
            if (string.IsNullOrWhiteSpace(exePath))
            {
                return;
            }

            var desired = $"\"{exePath}\"";
            if (!string.Equals(existing.Trim(), desired, StringComparison.OrdinalIgnoreCase))
            {
                key.SetValue(ValueName, desired);
            }
        }
        catch
        {
            // Ignore registry failure.
        }
    }

    public void SetEnabled(bool enabled)
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunSubKey, writable: true)
                            ?? Registry.CurrentUser.CreateSubKey(RunSubKey, writable: true);
            if (key is null)
            {
                return;
            }

            if (enabled)
            {
                var exePath = Environment.ProcessPath;
                if (!string.IsNullOrWhiteSpace(exePath))
                {
                    key.SetValue(ValueName, $"\"{exePath}\"");
                }
            }
            else
            {
                key.DeleteValue(ValueName, throwOnMissingValue: false);
            }
        }
        catch
        {
            // Ignore registry failure.
        }
    }
}
