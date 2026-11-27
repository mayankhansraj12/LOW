// swift-tools-version: 6.0
//
// LOW for macOS 14 and later. The app talks to the bundled `low host --stdio` with the
// protocol in docs/bridge-protocol.md. No package dependencies and no SwiftPM resources:
// icons are SF Symbols, colours come from the host's theme, fixtures are found by path.

import PackageDescription

let package = Package(
    name: "LOW",
    platforms: [.macOS(.v14)],
    targets: [
        // Codable and Sendable wire types, the envelope and JSON coding. Foundation only.
        .target(name: "LowProtocol"),
        .testTarget(name: "LowProtocolTests", dependencies: ["LowProtocol"]),
    ]
)
