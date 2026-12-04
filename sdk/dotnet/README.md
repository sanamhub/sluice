# Sluice for .NET

```csharp
using var client = new SluiceClient();
using var send = client.Send(["notes.txt"]);
Console.WriteLine(send.Ticket);

using var receive = client.Receive(ticket, "inbox");
await foreach (var e in receive.EventsAsync()) Console.WriteLine(e.RootElement);
using var outcome = await receive.WaitAsync();
```

`Sluice` targets .NET 10, binds the C ABI in `sdk/sluice-ffi` through source-generated
`LibraryImport`, and is trimming- and AOT-safe. The native library, `sluice_ffi`, ships beside the
app. To run the tests against a local build:

```sh
cargo build -p sluice-ffi --release
dotnet test --project sdk/dotnet/tests/Sluice.Tests -p:SluiceFfiDir=$PWD/target/release
```

Failures throw `SluiceException`, whose `Kind` is the engine's: network, verify, storage, policy,
cancelled or bug. Dispose transfers before their client.
