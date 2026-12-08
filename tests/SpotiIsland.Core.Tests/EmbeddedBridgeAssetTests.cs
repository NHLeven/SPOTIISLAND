using System.Text;
using SpotiIsland.Core.Server;

namespace SpotiIsland.Core.Tests;

public class EmbeddedBridgeAssetTests
{
    [Fact]
    public void ReadBridgeScript_ReturnsScriptMatchingRepositorySource()
    {
        var embedded = EmbeddedBridgeAsset.ReadBridgeScript();

        Assert.Contains("DEFAULT_PORT = 29741", embedded, StringComparison.Ordinal);
        Assert.Contains("ws://127.0.0.1:", embedded, StringComparison.Ordinal);

        var repoScriptPath = FindRepositoryBridgePath();
        var diskContent = File.ReadAllText(repoScriptPath, Encoding.UTF8);

        Assert.Equal(NormalizeLineEndings(diskContent), NormalizeLineEndings(embedded));
    }

    [Fact]
    public void TryWriteBridgeScript_CreatesDirectoriesAndWritesUtf8WithoutBom()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), $"spotiisland-bridge-test-{Guid.NewGuid():N}");
        var destination = Path.Combine(tempRoot, "nested", "Extensions", "spoti-island-bridge.js");

        try
        {
            var written = EmbeddedBridgeAsset.TryWriteBridgeScript(destination);

            Assert.True(written);
            Assert.True(File.Exists(destination));

            var bytes = File.ReadAllBytes(destination);
            var hasBom = bytes.Length >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
            Assert.False(hasBom);

            var actual = Encoding.UTF8.GetString(bytes);
            Assert.Equal(EmbeddedBridgeAsset.ReadBridgeScript(), actual);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
            {
                Directory.Delete(tempRoot, recursive: true);
            }
        }
    }

    [Fact]
    public void TryDeployBridgeScript_PrefersEmbeddedResourceOverStaleDiskFile()
    {
        var tempRoot = Path.Combine(Path.GetTempPath(), $"spotiisland-deploy-test-{Guid.NewGuid():N}");
        var staleFile = Path.Combine(tempRoot, "stale.js");
        var destination = Path.Combine(tempRoot, "Extensions", "spoti-island-bridge.js");

        try
        {
            Directory.CreateDirectory(tempRoot);
            File.WriteAllText(staleFile, "// stale bridge copy", new UTF8Encoding(false));

            var deployed = EmbeddedBridgeAsset.TryDeployBridgeScript(destination, staleFile);

            Assert.True(deployed);
            Assert.True(File.Exists(destination));

            var deployedText = File.ReadAllText(destination, Encoding.UTF8);
            Assert.DoesNotContain("// stale bridge copy", deployedText, StringComparison.Ordinal);
            Assert.Equal(EmbeddedBridgeAsset.ReadBridgeScript(), deployedText);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
            {
                Directory.Delete(tempRoot, recursive: true);
            }
        }
    }

    private static string FindRepositoryBridgePath()
    {
        var dir = new DirectoryInfo(AppContext.BaseDirectory);
        while (dir is not null)
        {
            var candidate = Path.Combine(dir.FullName, "spicetify-extension", "spoti-island-bridge.js");
            if (File.Exists(candidate))
            {
                return candidate;
            }

            dir = dir.Parent;
        }

        throw new FileNotFoundException("Could not locate spicetify-extension/spoti-island-bridge.js from test output directory.");
    }

    private static string NormalizeLineEndings(string value) =>
        value.Replace("\r\n", "\n", StringComparison.Ordinal);
}
