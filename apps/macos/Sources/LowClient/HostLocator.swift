import Darwin
import Foundation

/// Finds the `low` binary that runs as `low host --stdio`, in this order:
///
/// 1. `LOW_HOST_BIN`, when set: that file, and nothing else (a wrong override fails loudly
///    rather than quietly running some other `low`).
/// 2. The app bundle's helper, `LOW.app/Contents/Helpers/low`.
/// 3. `low` in each directory of `PATH`. (An app opened from the Finder gets a short
///    `PATH`, so this mostly serves `swift run` from a terminal.)
public struct HostLocator: Sendable {
    public var environment: [String: String]
    /// The app bundle; `nil` when there is none to look in.
    public var bundle: URL?

    public init(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        bundle: URL? = Bundle.main.bundleURL
    ) {
        self.environment = environment
        self.bundle = bundle
    }

    /// Why no binary was found.
    public struct NotFound: Error, Sendable, Equatable, CustomStringConvertible {
        public var description: String
        /// Every path that was tried, in order.
        public var searched: [String]
    }

    /// The binary to run. Throws `NotFound`.
    public func locate() throws -> URL {
        if let path = environment["LOW_HOST_BIN"], !path.isEmpty {
            let url = URL(fileURLWithPath: path).standardizedFileURL
            guard Self.isExecutable(url) else {
                throw NotFound(
                    description: "LOW_HOST_BIN is \(path), which is not an executable file",
                    searched: [url.path])
            }
            return url
        }
        let candidates = candidates
        if let found = candidates.first(where: Self.isExecutable) {
            return found
        }
        throw NotFound(
            description:
                "cannot find the low binary: it is not in the app bundle or on PATH; "
                + "set LOW_HOST_BIN to its path",
            searched: candidates.map(\.path))
    }

    /// Where `locate()` looks when `LOW_HOST_BIN` is not set, in order.
    public var candidates: [URL] {
        var urls: [URL] = []
        if let bundle {
            urls.append(bundle.appendingPathComponent("Contents/Helpers/low"))
        }
        for dir in (environment["PATH"] ?? "").split(separator: ":") where !dir.isEmpty {
            urls.append(URL(fileURLWithPath: String(dir)).appendingPathComponent("low"))
        }
        return urls
    }

    /// A regular file this process may execute.
    public static func isExecutable(_ url: URL) -> Bool {
        var info = stat()
        guard stat(url.path, &info) == 0, info.st_mode & S_IFMT == S_IFREG else { return false }
        return access(url.path, X_OK) == 0
    }
}
