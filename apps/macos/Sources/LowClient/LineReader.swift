import Foundation

/// Splits a byte stream into lines: the host's stdout (protocol messages) and stderr (its
/// log). A line ends with `\n`; a `\r` before it is dropped and empty lines are skipped.
/// Chunks may end anywhere, even inside a line or between `\r` and `\n`.
///
/// Every byte is looked at once, so a line of many megabytes that arrives in small chunks
/// costs no more than one that arrives whole.
///
/// A line longer than `limit` bytes is counted in `oversized` and either dropped (`.drop`,
/// for protocol lines: half a JSON object is no use) or cut to its first `limit` bytes
/// (`.truncate`, for log lines). The line after it is read normally.
public struct LineReader: Sendable {
    public enum Overflow: Sendable {
        case drop
        case truncate
    }

    public let limit: Int
    public let overflow: Overflow
    /// Lines longer than `limit` so far.
    public private(set) var oversized = 0

    /// The current line so far: at most `limit` bytes.
    private var partial = Data()
    /// The current line is longer than `limit`: skip the rest of it.
    private var skipping = false

    public init(limit: Int = 64 << 20, overflow: Overflow = .drop) {
        precondition(limit > 0, "a line limit must be positive")
        self.limit = limit
        self.overflow = overflow
    }

    /// Read a chunk. `line` is called for each line it completes, in order.
    public mutating func feed(
        _ bytes: UnsafeRawBufferPointer, _ line: (Data) throws -> Void
    ) rethrows {
        guard let base = bytes.baseAddress else { return }
        var start = 0
        while start < bytes.count {
            let rest = bytes.count - start
            if let newline = memchr(base + start, 0x0A, rest) {
                let end = base.distance(to: UnsafeRawPointer(newline))
                let segment = UnsafeRawBufferPointer(start: base + start, count: end - start)
                try take(segment, ends: true, line)
                start = end + 1
            } else {
                try take(
                    UnsafeRawBufferPointer(start: base + start, count: rest), ends: false, line)
                start = bytes.count
            }
        }
    }

    /// Read a chunk and return the lines it completes.
    public mutating func feed(_ data: Data) -> [Data] {
        var lines: [Data] = []
        data.withUnsafeBytes { feed($0) { lines.append($0) } }
        return lines
    }

    /// The end of the stream: the last line, if it had no `\n`.
    public mutating func finish() -> Data? {
        defer {
            partial = Data()
            skipping = false
        }
        if skipping && overflow == .drop { return nil }
        return Self.trimmed(partial)
    }

    /// Part of a line: all of what is left of it when `ends`.
    private mutating func take(
        _ segment: UnsafeRawBufferPointer, ends: Bool, _ line: (Data) throws -> Void
    ) rethrows {
        if !skipping {
            if partial.count + segment.count <= limit {
                guard ends else {
                    Self.append(segment, to: &partial)
                    return
                }
                let whole: Data
                if partial.isEmpty {
                    // The common case, a line inside one chunk: one copy.
                    whole = Data(bytes: segment.baseAddress!, count: segment.count)
                } else {
                    Self.append(segment, to: &partial)
                    whole = partial
                    partial = Data()
                }
                if let whole = Self.trimmed(whole) { try line(whole) }
                return
            }
            oversized += 1
            skipping = true
            if overflow == .truncate {
                let room = limit - partial.count
                Self.append(UnsafeRawBufferPointer(rebasing: segment[..<room]), to: &partial)
            } else {
                partial = Data()
            }
        }
        if ends {
            skipping = false
            let cut = partial
            partial = Data()
            if overflow == .truncate, let cut = Self.trimmed(cut) { try line(cut) }
        }
    }

    private static func append(_ bytes: UnsafeRawBufferPointer, to data: inout Data) {
        guard let base = bytes.baseAddress, !bytes.isEmpty else { return }
        data.append(base.assumingMemoryBound(to: UInt8.self), count: bytes.count)
    }

    /// The line without a trailing `\r`, or `nil` when that leaves nothing.
    private static func trimmed(_ line: Data) -> Data? {
        var line = line
        if line.last == 0x0D { line.removeLast() }
        return line.isEmpty ? nil : line
    }
}
