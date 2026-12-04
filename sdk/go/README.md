# Sluice for Go

```go
client, err := sluice.NewClient(nil)
send, err := client.Send([]string{"notes.txt"}, nil)
fmt.Println(send.Ticket())

recv, err := client.Receive(ticket, "inbox", nil)
for event, ok := recv.NextEvent(time.Second); ok; event, ok = recv.NextEvent(time.Second) {
	fmt.Println(string(event))
}
outcome, err := recv.Wait()
```

The package binds the C ABI in `sdk/sluice-ffi` through cgo. Build the library, then point cgo at it:

```sh
cargo build -p sluice-ffi --release
CGO_LDFLAGS="-L$PWD/target/release" go test ./sdk/go/...
```

At run time the library must be where the loader finds it: `LD_LIBRARY_PATH` on Linux,
`DYLD_LIBRARY_PATH` on macOS, beside the program on Windows. Events and outcomes are the JSON
objects `sluice --json` prints. Close transfers before their client.
