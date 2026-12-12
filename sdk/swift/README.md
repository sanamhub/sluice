# Sluice for Swift

A Swift package for iOS 15 and macOS 12 and later: the Swift UniFFI generates from
`sdk/sluice-uniffi`, over `SluiceFFI.xcframework`, which holds the engine as a static library for
iOS on arm64, the iOS simulator on arm64 and x86_64, and macOS on arm64 and x86_64. The engine runs
in process; there is no daemon to start.

```swift
import Sluice

let client = try Sluice(config: Config(home: home.path))
let send = try client.send(paths: [file.path])
print(send.ticket()!)                     // give this to the receiver

let recv = try client.receive(ticket: ticket, out: inbox.path)
while let event = recv.nextEvent() {
    print(event)                          // the JSON events of `sluice --json`
}
print(try recv.wait())
```

`inspect(ticket:)` lists what a ticket offers without fetching it. Errors are thrown as
`SluiceError`: `.Network`, `.Verify`, `.Storage`, `.Policy`, `.Cancelled` and `.Bug`. The calls
block, so make them off the main thread.

## Use a release

Each release carries `sluice-swift-<version>.zip`, a package whose binary target is the release's
`SluiceFFI.xcframework.zip`, named by URL and SwiftPM checksum. Unpack it and add it by path:

```swift
dependencies: [.package(path: "../sluice-swift-0.2.3")],
targets: [.target(name: "App", dependencies: [.product(name: "Sluice", package: "sluice-swift-0.2.3")])]
```

SwiftPM fetches the XCFramework on the first build and refuses one whose checksum differs. There is
no git repository to add by URL yet
([`docs/runbooks/releasing.md`](../../docs/runbooks/releasing.md#package-managers)).

## Build from a checkout

On macOS with Xcode, `build-xcframework.sh` builds the five targets, joins the simulator and macOS
architectures with `lipo`, writes `SluiceFFI.xcframework` and the generated `Sources/Sluice`, and
then this folder is a package:

```sh
bash sdk/swift/build-xcframework.sh
cd sdk/swift
swift test                                # runs on the macOS slice
```

`package-release.sh` packs what the release carries.
