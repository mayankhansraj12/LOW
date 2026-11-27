import Foundation
import LowClient
import LowProtocol
import Observation

/// The terminal view's grid, built from `term.frame`s. (Package S8.)
@MainActor @Observable public final class TerminalModel: SessionPart {
    public private(set) var cols = 0
    public private(set) var rows = 0
    public private(set) var cursor: TermCursor?
    /// Rows by `y`; rows not present are blank.
    public private(set) var lines: [Int: TermLine] = [:]
    public private(set) var isOpen = false
    @ObservationIgnored public private(set) var seq = 0

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    public func open(cols: Int, rows: Int) async throws {
        apply(try await client.termOpen(session, cols: cols, rows: rows))
        isOpen = true
    }

    public func close() async {
        isOpen = false
        try? await client.termClose(session)
    }

    public func send(_ input: TermInput) async throws {
        try await client.termInput(session, input)
    }

    public func resize(cols: Int, rows: Int) async throws {
        try await client.termResize(session, cols: cols, rows: rows)
    }

    public func apply(_ frame: TermFrame) {
        guard frame.full || frame.seq > seq else { return }
        seq = frame.seq
        cols = frame.cols
        rows = frame.rows
        cursor = frame.cursor
        if frame.full { lines = [:] }
        for line in frame.lines { lines[line.y] = line }
    }

    /// The grid as plain text, one line per row, runs placed at their columns (for tests
    /// and accessibility; S8 decides how wide glyphs read).
    public var text: String {
        (0..<rows).map { y in
            var row = ""
            var col = 0
            for run in lines[y]?.runs ?? [] {
                if run.x > col { row += String(repeating: " ", count: run.x - col) }
                row += run.t
                col = run.x + run.t.count
            }
            return row
        }.joined(separator: "\n")
    }

    public func reset(_ state: SessionState) {}

    public func apply(_ update: SessionUpdate) {}
}
