import Foundation
import LowClient
import Testing

@Suite("HostLocator")
struct HostLocatorTests {
    enum Kind {
        case executable
        case plainFile
        case directory
    }

    func scratch(_ tag: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("low-locator-\(tag)-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// A fresh folder holding `low`: an executable, a file without the x bit, or a folder.
    func folder(_ tag: String, _ kind: Kind) throws -> URL {
        let dir = try scratch(tag)
        let low = dir.appendingPathComponent("low")
        switch kind {
        case .executable: try script(at: low, mode: 0o755)
        case .plainFile: try script(at: low, mode: 0o644)
        case .directory:
            try FileManager.default.createDirectory(at: low, withIntermediateDirectories: true)
        }
        return dir
    }

    func script(at url: URL, mode: Int) throws {
        try Data("#!/bin/sh\n".utf8).write(to: url)
        try FileManager.default.setAttributes([.posixPermissions: mode], ofItemAtPath: url.path)
    }

    @Test("LOW_HOST_BIN first, then the bundle's helper, then PATH in order")
    func order() throws {
        let bin = try folder("bin", .executable)
        let plain = try folder("plain", .plainFile)
        let dir = try folder("dir", .directory)
        let other = try folder("other", .executable)
        let app = try scratch("app").appendingPathComponent("LOW.app")
        let helpers = app.appendingPathComponent("Contents/Helpers")
        try FileManager.default.createDirectory(at: helpers, withIntermediateDirectories: true)
        try script(at: helpers.appendingPathComponent("low"), mode: 0o755)
        defer {
            for url in [bin, plain, dir, other, app.deletingLastPathComponent()] {
                try? FileManager.default.removeItem(at: url)
            }
        }
        let path = [plain.path, dir.path, "", bin.path, other.path].joined(separator: ":")

        // PATH: a plain file and a folder named low are skipped; the first executable wins.
        let onPath = HostLocator(environment: ["PATH": path], bundle: nil)
        #expect(try onPath.locate() == bin.appendingPathComponent("low"))

        // The bundle's helper comes before PATH.
        let bundled = HostLocator(environment: ["PATH": path], bundle: app)
        #expect(try bundled.locate() == helpers.appendingPathComponent("low"))

        // LOW_HOST_BIN comes before both.
        let chosen = other.appendingPathComponent("low")
        let env = ["PATH": path, "LOW_HOST_BIN": chosen.path]
        #expect(try HostLocator(environment: env, bundle: app).locate() == chosen)
    }

    @Test("a wrong LOW_HOST_BIN fails instead of falling back; nothing found says where it looked")
    func failures() throws {
        let bin = try folder("bin", .executable)
        defer { try? FileManager.default.removeItem(at: bin) }
        let wrong = HostLocator(
            environment: ["LOW_HOST_BIN": "/nonexistent/low", "PATH": bin.path], bundle: nil)
        #expect(throws: HostLocator.NotFound.self) { try wrong.locate() }

        let nowhere = HostLocator(environment: ["PATH": "/nonexistent:/also-not"], bundle: nil)
        do {
            _ = try nowhere.locate()
            Issue.record("expected NotFound")
        } catch let error as HostLocator.NotFound {
            #expect(error.searched == ["/nonexistent/low", "/also-not/low"])
            #expect(error.description.contains("LOW_HOST_BIN"))
        }
    }
}
