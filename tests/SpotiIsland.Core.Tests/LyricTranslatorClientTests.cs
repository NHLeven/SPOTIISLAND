using System.Net;
using System.Text;
using System.Web;
using SpotiIsland.Core.Lyrics;

namespace SpotiIsland.Core.Tests;

public class LyricTranslatorClientTests
{
    [Fact]
    public void ParseTranslateResponse_SupportsDjObjectFormat()
    {
        const string json = """
        {
          "sentences": [
            { "trans": "Xin chào thế giới\n", "orig": "Hello world\n" },
            { "trans": "Hát cùng nhau", "orig": "Sing together" }
          ]
        }
        """;

        var parsed = LyricTranslatorClient.ParseTranslateResponse(json);
        Assert.Equal("Xin chào thế giới\nHát cùng nhau", parsed);
    }

    [Fact]
    public void ParseTranslateResponse_SupportsLegacyNestedArrayFormat()
    {
        const string json = """
        [
          [
            ["Xin chào ", "Hello ", null, null, 1],
            ["thế giới", "world", null, null, 1]
          ],
          null,
          "en"
        ]
        """;

        var parsed = LyricTranslatorClient.ParseTranslateResponse(json);
        Assert.Equal("Xin chào thế giới", parsed);
    }

    [Fact]
    public void NormalizeTranslation_DropsEmptyAndIdenticalTranslations()
    {
        Assert.Null(LyricTranslatorClient.NormalizeTranslation("Hello", null));
        Assert.Null(LyricTranslatorClient.NormalizeTranslation("Hello", "   "));
        Assert.Null(LyricTranslatorClient.NormalizeTranslation("Hello World", "hello world"));
        Assert.Equal("Xin chào thế giới", LyricTranslatorClient.NormalizeTranslation("Hello world", "  Xin chào thế giới  "));
    }

    [Fact]
    public async Task TranslateBatchAsync_SplitsBatchesAndUsesCache()
    {
        var requestCount = 0;
        var handler = new StubHttpMessageHandler(async request =>
        {
            requestCount++;
            var body = await request.Content!.ReadAsStringAsync();
            var parsedForm = HttpUtility.ParseQueryString(body);
            var q = parsedForm["q"] ?? string.Empty;
            var lines = q.Split('\n');
            var translated = string.Join("\n", lines.Select(l => $"VI:{l}"));
            var json = $"{{\"sentences\":[{{\"trans\":{System.Text.Json.JsonSerializer.Serialize(translated)}}}]}}";
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(json, Encoding.UTF8, "application/json")
            };
        });

        using var httpClient = new HttpClient(handler);
        using var client = new LyricTranslatorClient(httpClient);

        var first = await client.TranslateBatchAsync(["Line one", "Line two"], "vi");
        Assert.Equal(2, first.Count);
        Assert.Equal("VI:Line one", first[0]);
        Assert.Equal("VI:Line two", first[1]);
        Assert.Equal(1, requestCount);

        var second = await client.TranslateBatchAsync(["Line one", "Line two"], "vi");
        Assert.Equal(first, second);
        Assert.Equal(1, requestCount);
    }

    [Fact]
    public async Task TranslateBatchAsync_FallsBackPerLineWhenBatchSplitCountMismatches()
    {
        var requests = new List<string>();
        var handler = new StubHttpMessageHandler(async request =>
        {
            var body = await request.Content!.ReadAsStringAsync();
            var parsedForm = HttpUtility.ParseQueryString(body);
            var q = parsedForm["q"] ?? string.Empty;
            requests.Add(q);

            string translated = q.Contains('\n')
                ? "Merged onto single line without newline"
                : $"Dịch({q})";

            var json = $"{{\"sentences\":[{{\"trans\":{System.Text.Json.JsonSerializer.Serialize(translated)}}}]}}";
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(json, Encoding.UTF8, "application/json")
            };
        });

        using var httpClient = new HttpClient(handler);
        using var client = new LyricTranslatorClient(httpClient);

        var result = await client.TranslateBatchAsync(["Hello", "Goodbye"], "vi");

        Assert.Equal(3, requests.Count);
        Assert.Equal("Dịch(Hello)", result[0]);
        Assert.Equal("Dịch(Goodbye)", result[1]);
    }

    private sealed class StubHttpMessageHandler : HttpMessageHandler
    {
        private readonly Func<HttpRequestMessage, Task<HttpResponseMessage>> _responder;

        public StubHttpMessageHandler(Func<HttpRequestMessage, Task<HttpResponseMessage>> responder)
        {
            _responder = responder;
        }

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
            => _responder(request);
    }
}
