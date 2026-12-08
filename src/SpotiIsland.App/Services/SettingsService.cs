using System.IO;
using System.Text.Json;

namespace SpotiIsland.App.Services;

public sealed class AppSettings
{
    public double WindowLeft { get; set; }
    public double WindowTop { get; set; }
    public bool HasCustomPosition { get; set; }
    public bool ShowCompactLyric { get; set; } = false;
    public bool TranslateLyrics { get; set; } = false;
    public string TranslationLanguage { get; set; } = "vi";
    public bool HideWhenSpotifyVisible { get; set; } = true;
    public bool HideInFullscreen { get; set; } = true;
    public bool AutoCollapseOnDeactivate { get; set; }
    public int Port { get; set; } = 29741;
}

public sealed class SettingsService
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true
    };

    private readonly string _settingsPath;

    public SettingsService()
    {
        var folder = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
            "SpotiIsland");
        _settingsPath = Path.Combine(folder, "settings.json");
    }

    public AppSettings Load()
    {
        try
        {
            if (!File.Exists(_settingsPath))
            {
                return new AppSettings();
            }

            var json = File.ReadAllText(_settingsPath);
            return JsonSerializer.Deserialize<AppSettings>(json, JsonOptions) ?? new AppSettings();
        }
        catch
        {
            return new AppSettings();
        }
    }

    public void Save(AppSettings settings)
    {
        try
        {
            var dir = Path.GetDirectoryName(_settingsPath);
            if (!string.IsNullOrEmpty(dir))
            {
                Directory.CreateDirectory(dir);
            }

            var json = JsonSerializer.Serialize(settings, JsonOptions);
            File.WriteAllText(_settingsPath, json);
        }
        catch
        {
            // Ignore settings write failure.
        }
    }
}
