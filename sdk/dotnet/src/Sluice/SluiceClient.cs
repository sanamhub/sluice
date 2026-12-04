using System.Text.Json;
using System.Text.Json.Serialization;

namespace Sluice;

/// <summary>How a client reaches peers and where it keeps its stores.</summary>
/// <param name="Home">The Sluice home; <c>null</c> is the one the CLI uses.</param>
/// <param name="Relay">A relay URL, such as a self-hosted <c>sluice-relay</c>.</param>
/// <param name="N0Relays">Use the public relays run by n0, the makers of iroh.</param>
public sealed record ClientOptions(string? Home = null, string? Relay = null, bool N0Relays = false);

/// <summary>How a send serves its ticket.</summary>
/// <param name="Keep"><c>null</c> stops after one download, 0 serves until cancelled, n serves n receivers.</param>
/// <param name="ExpiresIn">Seconds until the ticket expires; <c>null</c> is the CLI's default.</param>
public sealed record SendOptions(uint? Keep = null, ulong? ExpiresIn = null);

/// <summary>How a receive saves what it fetches.</summary>
/// <param name="Force">Replace files that already exist.</param>
/// <param name="Include">Globs of the paths to fetch; empty fetches everything.</param>
/// <param name="Mirrors">Tickets of other senders of the same content, fetched from at once.</param>
public sealed record ReceiveOptions(bool Force = false, IReadOnlyList<string>? Include = null, IReadOnlyList<string>? Mirrors = null);

/// <summary>One entry of a ticket's manifest.</summary>
public sealed record Entry(
    [property: JsonPropertyName("path")] string Path,
    [property: JsonPropertyName("kind")] string Kind,
    [property: JsonPropertyName("size")] ulong Size,
    [property: JsonPropertyName("mtime_ms")] ulong MtimeMs);

/// <summary>
/// A Sluice client: one engine runtime, shared by every transfer it starts. Dispose transfers
/// before the client.
/// </summary>
public sealed class SluiceClient : IDisposable
{
    private IntPtr _handle;

    /// <summary>Starts a client.</summary>
    public SluiceClient(ClientOptions? options = null)
    {
        var config = JsonSerializer.Serialize(options ?? new ClientOptions(), SluiceJson.Default.ClientOptions);
        _handle = Native.Check(Native.ClientNew(config, out var error), error);
    }

    /// <summary>The native library's version, such as <c>0.2.0</c>.</summary>
    public static string Version =>
        System.Runtime.InteropServices.Marshal.PtrToStringUTF8(Native.Version()) ?? "";

    /// <summary>Starts sending <paramref name="paths"/>. The ticket is ready on return.</summary>
    public Transfer Send(IEnumerable<string> paths, SendOptions? options = null)
    {
        var json = JsonSerializer.Serialize(paths.Select(System.IO.Path.GetFullPath).ToArray(), SluiceJson.Default.StringArray);
        var config = options is null ? null : JsonSerializer.Serialize(options, SluiceJson.Default.SendOptions);
        return new Transfer(Native.Check(Native.Send(Live(), json, config, out var error), error));
    }

    /// <summary>Starts receiving <paramref name="ticket"/> into the folder <paramref name="output"/>.</summary>
    public Transfer Receive(string ticket, string output, ReceiveOptions? options = null)
    {
        var config = options is null ? null : JsonSerializer.Serialize(options, SluiceJson.Default.ReceiveOptions);
        var handle = Native.Receive(Live(), ticket.Trim(), System.IO.Path.GetFullPath(output), config, out var error);
        return new Transfer(Native.Check(handle, error));
    }

    /// <summary>What <paramref name="ticket"/> offers, read from its manifest without fetching content.</summary>
    public IReadOnlyList<Entry> Inspect(string ticket)
    {
        var result = Native.Check(Native.Inspect(Live(), ticket.Trim(), out var error), error);
        return JsonSerializer.Deserialize(Native.Take(result)!, SluiceJson.Default.ListEntry) ?? [];
    }

    private IntPtr Live() =>
        _handle != IntPtr.Zero ? _handle : throw new ObjectDisposedException(nameof(SluiceClient));

    /// <summary>Frees the client.</summary>
    public void Dispose()
    {
        var handle = Interlocked.Exchange(ref _handle, IntPtr.Zero);
        if (handle != IntPtr.Zero)
        {
            Native.ClientFree(handle);
        }
    }
}
