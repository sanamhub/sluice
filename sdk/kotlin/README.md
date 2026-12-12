# Sluice for Kotlin on Android

An Android library: the Kotlin UniFFI generates from `sdk/sluice-uniffi`, and the engine built for
`arm64-v8a`, `armeabi-v7a`, `x86_64` and `x86`, from Android 7.0 (API 24). The engine runs in
process; there is no daemon to start.

```kotlin
import com.sluicedrop.sluice.Config
import com.sluicedrop.sluice.Sluice

Sluice(Config(home = context.filesDir.path)).use { client ->
    val send = client.send(listOf(file.path))
    println(send.ticket())                // give this to the receiver

    val recv = client.receive(ticket, inbox.path)
    while (true) {
        val event = recv.nextEvent() ?: break
        println(event)                    // the JSON events of `sluice --json`
    }
    println(recv.wait())
}
```

`inspect(ticket)` lists what a ticket offers without fetching it. Errors are thrown as
`SluiceException` subclasses: `Network`, `Verify`, `Storage`, `Policy`, `Cancelled` and `Bug`. The
calls block, so make them off the main thread.

## Use a release

Each release carries `sluice-android-<version>.aar`. The AAR names no dependencies, so add JNA, which
UniFFI calls the library through, beside it:

```kotlin
dependencies {
    implementation(files("libs/sluice-android-0.2.3.aar"))
    implementation("net.java.dev.jna:jna:5.19.1@aar")
}
```

The AAR's `consumer-rules.pro` keeps JNA and the bindings through R8. It is not on Maven Central yet
([`docs/runbooks/releasing.md`](../../docs/runbooks/releasing.md#package-managers)).

## Build from a checkout

`build-aar.sh` writes the generated Kotlin to `src/main/kotlin` and each ABI's `libsluice.so` to
`src/main/jniLibs`. It needs [cargo-ndk](https://github.com/bbqsrc/cargo-ndk) and an NDK in
`ANDROID_NDK_HOME`. Gradle 9.6 or later then builds the AAR and runs the unit tests on the host JVM,
against the host build of the library in `target/release`:

```sh
bash sdk/kotlin/build-aar.sh
cd sdk/kotlin
gradle assembleRelease testReleaseUnitTest   # build/outputs/aar/sluice-android-release.aar
```

The unit tests load the host library, so they run on Linux and macOS.
