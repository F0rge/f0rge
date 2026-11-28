// swift-tools-version: 6.0
import PackageDescription

// ponytail: plain SwiftPM, no Xcode project; scripts/bundle.sh wraps the executable into Journal.app.
let package = Package(
    name: "Journal",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "JournalCore", targets: ["JournalCore"]),
        .executable(name: "Journal", targets: ["Journal"]),
    ],
    targets: [
        .target(name: "JournalCore"),
        .executableTarget(name: "Journal", dependencies: ["JournalCore"]),
        .testTarget(name: "JournalCoreTests", dependencies: ["JournalCore"]),
    ]
)
