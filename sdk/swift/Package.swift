// swift-tools-version:5.9
// Sluice for Swift, from a checkout: build-xcframework.sh writes SluiceFFI.xcframework and
// Sources/Sluice/Sluice.swift first. A release carries this manifest with the binary target taken
// from the release's own XCFramework by URL and checksum (package-release.sh).
import PackageDescription

let package = Package(
    name: "Sluice",
    platforms: [.iOS(.v15), .macOS(.v12)],
    products: [
        .library(name: "Sluice", targets: ["Sluice"]),
    ],
    targets: [
        .binaryTarget(name: "SluiceFFI", path: "SluiceFFI.xcframework"),
        .target(
            name: "Sluice",
            dependencies: ["SluiceFFI"],
            path: "Sources/Sluice",
            // The XCFramework holds static libraries, which name none of the system frameworks
            // the Rust code links against, so the target names them.
            linkerSettings: [
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
        .testTarget(name: "SluiceTests", dependencies: ["Sluice"], path: "Tests/SluiceTests"),
    ]
)
