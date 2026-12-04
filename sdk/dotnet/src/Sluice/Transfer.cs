using System.Text.Json;

namespace Sluice;

/// <summary>
/// A send or a receive running in the background. Events and the outcome are the JSON objects
/// <c>sluice --json</c> prints. Disposing a running transfer cancels it.
/// </summary>
public sealed class Transfer : IDisposable
{
    private IntPtr _handle;
    private Task<string>? _outcome;
    private readonly object _gate = new();

    internal Transfer(IntPtr handle)
    {
        _handle = handle;
    }

    /// <summary>The ticket of a send; <c>null</c> for a receive.</summary>
    public string? Ticket => Native.Take(Native.TransferTicket(Live()));

    /// <summary>The next event, waiting up to <paramref name="timeout"/>; <c>null</c> when none came or the transfer ended.</summary>
    public JsonDocument? NextEvent(TimeSpan timeout)
    {
        var ms = (uint)Math.Clamp(timeout.TotalMilliseconds, 0, uint.MaxValue);
        var json = Native.Take(Native.TransferNextEvent(Live(), ms));
        return json is null ? null : JsonDocument.Parse(json);
    }

    /// <summary>Every event, ending when the transfer ends.</summary>
    public async IAsyncEnumerable<JsonDocument> EventsAsync(
        [System.Runtime.CompilerServices.EnumeratorCancellation] CancellationToken cancel = default)
    {
        var outcome = Outcome();
        while (!cancel.IsCancellationRequested)
        {
            var next = await Task.Run(() => NextEvent(TimeSpan.FromMilliseconds(250)), cancel);
            if (next is not null)
            {
                yield return next;
            }
            else if (outcome.IsCompleted)
            {
                yield break;
            }
        }
    }

    /// <summary>Blocks until the transfer ends, and returns its outcome.</summary>
    /// <exception cref="SluiceException">The transfer failed or was cancelled.</exception>
    public JsonDocument Wait() => JsonDocument.Parse(Outcome().GetAwaiter().GetResult());

    /// <summary>Waits for the outcome off the calling thread.</summary>
    public async Task<JsonDocument> WaitAsync() => JsonDocument.Parse(await Outcome());

    /// <summary>The one native wait, shared by every caller.</summary>
    private Task<string> Outcome()
    {
        lock (_gate)
        {
            var handle = Live();
            return _outcome ??= Task.Run(() =>
            {
                var outcome = Native.Check(Native.TransferWait(handle, out var error), error);
                return Native.Take(outcome)!;
            });
        }
    }

    /// <summary>Stops the transfer. A receive keeps its partial store, so receiving again resumes.</summary>
    public void Cancel() => Native.TransferCancel(Live());

    private IntPtr Live() =>
        _handle != IntPtr.Zero ? _handle : throw new ObjectDisposedException(nameof(Transfer));

    /// <summary>Frees the transfer, cancelling it if it still runs.</summary>
    public void Dispose()
    {
        IntPtr handle;
        lock (_gate)
        {
            handle = _handle;
            _handle = IntPtr.Zero;
        }
        if (handle == IntPtr.Zero)
        {
            return;
        }
        // A wait in flight holds the handle, so cancel and let it return before freeing.
        Native.TransferCancel(handle);
        try
        {
            _outcome?.Wait();
        }
        catch (AggregateException)
        {
        }
        Native.TransferFree(handle);
    }
}
