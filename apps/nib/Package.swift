// swift-tools-version: 6.0
import PackageDescription

// ponytail: plain SwiftPM, no Xcode project; scripts/bundle.sh wraps the executable into Nib.app.
let package = Package(
    name: "Nib",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "NibCore", targets: ["NibCore"]),
        .executable(name: "Nib", targets: ["Nib"]),
    ],
    targets: [
        .target(name: "NibCore"),
        .executableTarget(name: "Nib", dependencies: ["NibCore"]),
        .testTarget(name: "NibCoreTests", dependencies: ["NibCore"]),
        .testTarget(name: "NibAppTests", dependencies: ["Nib", "NibCore"]),
    ]
)
