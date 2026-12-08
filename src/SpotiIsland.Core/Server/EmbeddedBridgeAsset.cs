using System.Text;

namespace SpotiIsland.Core.Server;

public static class EmbeddedBridgeAsset
{
    public const string ResourceName = "SpotiIsland.Core.Resources.spoti-island-bridge.js";

    private static readonly Encoding Utf8NoBom = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false);

    public static string ReadBridgeScript()
    {
        using var stream = typeof(EmbeddedBridgeAsset).Assembly.GetManifestResourceStream(ResourceName);
        if (stream is null)
        {
            throw new InvalidOperationException($"Embedded resource '{ResourceName}' was not found.");
        }

        using var reader = new StreamReader(stream, Encoding.UTF8, detectEncodingFromByteOrderMarks: true);
        var content = reader.ReadToEnd();
        if (string.IsNullOrWhiteSpace(content))
        {
            throw new InvalidOperationException($"Embedded resource '{ResourceName}' is empty.");
        }

        return content;
    }

    public static bool TryWriteBridgeScript(string destinationPath)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationPath);

        using var stream = typeof(EmbeddedBridgeAsset).Assembly.GetManifestResourceStream(ResourceName);
        if (stream is null)
        {
            return false;
        }

        using var reader = new StreamReader(stream, Encoding.UTF8, detectEncodingFromByteOrderMarks: true);
        var content = reader.ReadToEnd();
        if (string.IsNullOrWhiteSpace(content))
        {
            return false;
        }

        var parentDir = Path.GetDirectoryName(destinationPath);
        if (!string.IsNullOrWhiteSpace(parentDir))
        {
            Directory.CreateDirectory(parentDir);
        }

        File.WriteAllText(destinationPath, content, Utf8NoBom);
        return true;
    }

    public static bool TryDeployBridgeScript(string destinationPath, string? fallbackDiskPath = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(destinationPath);

        if (TryWriteBridgeScript(destinationPath))
        {
            return true;
        }

        if (!string.IsNullOrWhiteSpace(fallbackDiskPath) && File.Exists(fallbackDiskPath))
        {
            var parentDir = Path.GetDirectoryName(destinationPath);
            if (!string.IsNullOrWhiteSpace(parentDir))
            {
                Directory.CreateDirectory(parentDir);
            }

            File.Copy(fallbackDiskPath, destinationPath, overwrite: true);
            return true;
        }

        return false;
    }
}
