// swift-tools-version: 6.0
//
// LOW for macOS 14 and later. The app talks to the bundled `low host --stdio` with the
// protocol in docs/bridge-protocol.md. No package dependencies and no SwiftPM resources:
// icons are SF Symbols, colours come from the host's theme, fixtures are found by path.
//
// Every target is declared here so that no work package needs to edit this file.

import PackageDescription

let package = Package(
    name: "LOW",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "LowApp", targets: ["LowApp"]),
        .executable(name: "LowFakeHost", targets: ["LowFakeHost"]),
    ],
    targets: [
        // Codable and Sendable wire types, the envelope and JSON coding. Foundation only.
        .target(name: "LowProtocol"),
        // The LowClient seam, the host connection, FakeHost and FixturePlayer. Foundation only.
        .target(name: "LowClient", dependencies: ["LowProtocol"]),
        // @MainActor @Observable models. Foundation and Observation; no SwiftUI or AppKit.
        .target(name: "LowModels", dependencies: ["LowProtocol", "LowClient"]),
        // SwiftUI views and AppKit wrappers.
        .target(name: "LowUI", dependencies: ["LowModels", "LowClient", "LowProtocol"]),
        // The app: scenes, menus, the notifier, --demo and --self-test.
        .executableTarget(
            name: "LowApp",
            dependencies: ["LowUI", "LowModels", "LowClient", "LowProtocol"]
        ),
        // Replays a fixture on stdin and stdout, for the transport tests.
        .executableTarget(name: "LowFakeHost", dependencies: ["LowClient", "LowProtocol"]),

        .testTarget(name: "LowProtocolTests", dependencies: ["LowProtocol"]),
        .testTarget(
            name: "LowClientTests",
            dependencies: ["LowClient", "LowProtocol", "LowFakeHost"]
        ),
        .testTarget(
            name: "LowModelsTests",
            dependencies: ["LowModels", "LowClient", "LowProtocol"]
        ),
        .testTarget(
            name: "LowUITests",
            dependencies: ["LowUI", "LowModels", "LowClient", "LowProtocol"]
        ),
    ]
)
