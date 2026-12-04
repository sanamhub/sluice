using System.Text.Json;

namespace Sluice;

/// <summary>A Sluice call that failed, with the engine's kind and message.</summary>
public sealed class SluiceException : Exception
{
    /// <summary>
    /// <c>network</c>, <c>verify</c>, <c>storage</c>, <c>policy</c>, <c>cancelled</c> or <c>bug</c>,
    /// as <c>sluice --json</c> names them.
    /// </summary>
    public string Kind { get; }

    /// <summary>Makes an exception of <paramref name="kind"/>.</summary>
    public SluiceException(string kind, string message)
        : base(message)
    {
        Kind = kind;
    }

    internal static SluiceException FromJson(string? json)
    {
        if (json is null)
        {
            return new SluiceException("bug", "the call failed and gave no reason");
        }
        try
        {
            using var document = JsonDocument.Parse(json);
            var root = document.RootElement;
            var kind = root.TryGetProperty("kind", out var k) ? k.GetString() : null;
            var message = root.TryGetProperty("message", out var m) ? m.GetString() : null;
            return new SluiceException(kind ?? "bug", message ?? json);
        }
        catch (JsonException)
        {
            return new SluiceException("bug", json);
        }
    }
}
