using System.Runtime.InteropServices;

namespace Sluice;

/// <summary>The C ABI of sdk/sluice-ffi, as include/sluice.h declares it.</summary>
internal static partial class Native
{
    private const string Library = "sluice_ffi";

    [LibraryImport(Library, EntryPoint = "sluice_version")]
    internal static partial IntPtr Version();

    [LibraryImport(Library, EntryPoint = "sluice_string_free")]
    internal static partial void StringFree(IntPtr text);

    [LibraryImport(Library, EntryPoint = "sluice_client_new", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr ClientNew(string? configJson, out IntPtr error);

    [LibraryImport(Library, EntryPoint = "sluice_client_free")]
    internal static partial void ClientFree(IntPtr client);

    [LibraryImport(Library, EntryPoint = "sluice_send", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr Send(IntPtr client, string pathsJson, string? configJson, out IntPtr error);

    [LibraryImport(Library, EntryPoint = "sluice_receive", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr Receive(
        IntPtr client,
        string ticket,
        string output,
        string? configJson,
        out IntPtr error);

    [LibraryImport(Library, EntryPoint = "sluice_inspect", StringMarshalling = StringMarshalling.Utf8)]
    internal static partial IntPtr Inspect(IntPtr client, string ticket, out IntPtr error);

    [LibraryImport(Library, EntryPoint = "sluice_transfer_ticket")]
    internal static partial IntPtr TransferTicket(IntPtr transfer);

    [LibraryImport(Library, EntryPoint = "sluice_transfer_next_event")]
    internal static partial IntPtr TransferNextEvent(IntPtr transfer, uint timeoutMs);

    [LibraryImport(Library, EntryPoint = "sluice_transfer_wait")]
    internal static partial IntPtr TransferWait(IntPtr transfer, out IntPtr error);

    [LibraryImport(Library, EntryPoint = "sluice_transfer_cancel")]
    internal static partial void TransferCancel(IntPtr transfer);

    [LibraryImport(Library, EntryPoint = "sluice_transfer_free")]
    internal static partial void TransferFree(IntPtr transfer);

    /// <summary>Reads a string the library returned and frees it. <c>null</c> for a null pointer.</summary>
    internal static string? Take(IntPtr text)
    {
        if (text == IntPtr.Zero)
        {
            return null;
        }
        try
        {
            return Marshal.PtrToStringUTF8(text);
        }
        finally
        {
            StringFree(text);
        }
    }

    /// <summary>The result of a call that returns a pointer or sets <paramref name="error"/>.</summary>
    internal static IntPtr Check(IntPtr result, IntPtr error)
    {
        if (result != IntPtr.Zero)
        {
            Take(error);
            return result;
        }
        throw SluiceException.FromJson(Take(error));
    }
}
