import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI

// The self-test's cases after the first idle window (ui-spec 10.5, 1.4): two idle seconds
// in the terminal view, and "Jump to latest" from the top of a long transcript.

extension SelfTest {
    /// The terminal view of the session on screen: open it, let it settle, count the host's
    /// event batches in two idle seconds, then go back to the rich view.
    func terminalIdle(_ session: SessionModel) async -> (count: Int, kinds: [String]) {
        model.setView(.terminal, for: session.id)
        try? await Task.sleep(for: .milliseconds(500))
        await session.terminal.idle()
        var kinds: [String] = []
        let start = Date()
        model.eventTap = { events in
            let at = Int(Date().timeIntervalSince(start) * 1000)
            kinds += events.map { "\(Self.kind($0))@\(at)ms" }
        }
        let batches = model.batchesApplied
        try? await Task.sleep(for: .seconds(2))
        let idle = model.batchesApplied - batches
        model.eventTap = nil
        model.setView(.rich, for: session.id)
        return (idle, kinds)
    }

    /// An event's kind, for the report: `term`, `session`, `app.status`, ...
    static func kind(_ event: HostEvent) -> String {
        switch event {
        case .app(.status(_, let status, _, _)): "app.status(\(status.rawValue))"
        case .app(let e): "app." + "\(e)".prefix { $0 != "(" }
        case .session: "session"
        case .term(let f): f.full ? "term.full" : "term(\(f.lines.count) rows)"
        case .job: "job"
        case .termExit: "term.exit"
        case .external: "external"
        case .attachProgress: "attach.progress"
        case .disconnected: "disconnected"
        case .reconnected: "reconnected"
        }
    }

    /// What the jump case found: how far from the end the view is, and whether the pill
    /// is still there.
    struct JumpResult {
        var distance: Double
        var pill: Bool
        var ok: Bool { distance <= 1 && !pill }
    }

    /// 400 rows whose heights differ a lot, scrolled to the top in a window of their own,
    /// then the pill: the view must land at the true end (at most 1 point from it), with
    /// no pill, within three seconds. The same case as `TranscriptViewTests.jump`.
    func jumpFromTop() async -> JumpResult {
        let session = SessionModel(id: "self-test-jump", client: FakeHost(), env: model.env)
        let cells = (0..<400).map { (i: Int) -> Cell in
            guard i % 3 == 0 else {
                return Cell(index: i, version: 1, kind: .notice, level: .info, text: "notice \(i)")
            }
            let lines = (0...(i * 7 % 30)).map { "line \($0) of \(i)" }
            return Cell(
                index: i, version: 1, kind: .user, text: lines.joined(separator: "\n"),
                item: ItemID(i))
        }
        session.reset(
            SessionState(
                id: session.id, cwd: "/", totalCells: cells.count, cells: cells,
                status: Status(model: "self-test")))
        let transcript = session.transcript
        let probe = TranscriptProbe()
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(
            rootView: TranscriptView(model: transcript).environment(\.transcriptProbe, probe))
        window.contentView = host
        defer { window.close() }

        await pump(20, host)
        // A long way up, past rows the stack has never laid out.
        for _ in 0..<12 {
            await wheel(4000, times: 10, host)
            if (Self.scrollView(in: host)?.contentView.bounds.origin.y ?? 0) <= 1 { break }
        }
        transcript.jumpToLatest()
        let end = Date().addingTimeInterval(3)
        while Date() < end {
            await pump(1, host)
            if Self.distanceFromEnd(host) <= 1 && probe.live.contains(399) { break }
        }
        await pump(10, host)
        return JumpResult(distance: Self.distanceFromEnd(host), pill: transcript.pill != nil)
    }

    /// Let SwiftUI update and lay out, `turns` times 10 ms.
    private func pump(_ turns: Int, _ host: NSView) async {
        for _ in 0..<turns {
            try? await Task.sleep(for: .milliseconds(10))
            host.layoutSubtreeIfNeeded()
        }
    }

    /// The wheel turned towards the top.
    private func wheel(_ dy: Int32, times: Int, _ host: NSView) async {
        guard let scroll = Self.scrollView(in: host) else { return }
        for _ in 0..<times {
            let event = CGEvent(
                scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: dy,
                wheel2: 0, wheel3: 0)
            if let event, let ns = NSEvent(cgEvent: event) { scroll.scrollWheel(with: ns) }
        }
        await pump(3, host)
    }

    /// The transcript's scroll view: the outermost one.
    private static func scrollView(in view: NSView) -> NSScrollView? {
        if let s = view as? NSScrollView, s.documentView != nil { return s }
        for sub in view.subviews {
            if let s = scrollView(in: sub) { return s }
        }
        return nil
    }

    /// How far the content's end is below the visible part.
    private static func distanceFromEnd(_ host: NSView) -> Double {
        guard let scroll = scrollView(in: host), let doc = scroll.documentView else {
            return .infinity
        }
        let clip = scroll.contentView.bounds
        return Double(doc.frame.height - clip.height - clip.origin.y)
    }
}

// Attached files (plan-attachments 10): a tray of three files held still (`attach`), and
// a drag of files that enters the chat area and leaves (`attach_drop`). On the demo's
// FakeHost the `attach.*` methods answer as attach.jsonl does; on the real host the files
// are written for the case into a folder of its own.
extension SelfTest {
    /// A sent message's gallery and a tray of three files: two images and a PDF go with a
    /// message (on the demo's FakeHost the message's cell is put as the host would), then
    /// an image, a PDF and a Markdown file wait in the tray; two idle seconds follow with
    /// the composer focused.
    func attachCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        let fake = model.client as? FakeHost
        fake?.replyAttach()
        let files: [URL]
        let sent: [URL]
        do {
            files = try Self.attachFiles()
            sent = try Self.attachFiles(
                named: ["before.png", "spec.pdf", "after.png"], folder: "sent")
        } catch {
            return SelfTestCase(name: "attach", problem: "cannot write the files: \(error)")
        }
        let composer = session.composer
        var sending = sent.count
        if let fake {
            fake.emit(.session(Self.sentCell(session, sent)))
        } else {
            if let problem = await stageAll(composer, sent) {
                return SelfTestCase(name: "attach", problem: "sending: " + problem)
            }
            // A file the model cannot take as it is waits for a choice: it stays behind.
            for file in composer.files where file.choice != nil { composer.removeFile(file.id) }
            await composer.settle()
            sending = composer.files.count
            composer.edited("Compare the two pictures.", caret: 25)
            let before = session.transcript.cells.count
            do {
                try await composer.send()
            } catch {
                return SelfTestCase(name: "attach", problem: "session.send failed: \(error)")
            }
            let limit = Date().addingTimeInterval(30)
            while Date() < limit
                && (session.composer.busy || session.transcript.cells.count <= before + 1)
            {
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
        func carried() -> Bool {
            session.transcript.cells.contains { ($0.files ?? []).count == sending }
        }
        let shown = Date().addingTimeInterval(5)
        while !carried() && Date() < shown { try? await Task.sleep(for: .milliseconds(20)) }
        guard carried() else {
            return SelfTestCase(
                name: "attach", problem: "no message carried the \(sending) files sent")
        }
        if let problem = await stageAll(composer, files) {
            return SelfTestCase(name: "attach", problem: problem)
        }
        model.window.requestFocus(.composer)
        composer.requestFocus()
        try? await Task.sleep(for: Self.settle)
        return await hold()
    }

    /// Stage `files` in the composer's tray and wait until each is read and planned (ready,
    /// or waiting for a choice); why not, else.
    func stageAll(_ composer: ComposerModel, _ files: [URL]) async -> String? {
        composer.attach(files)
        func waiting() -> Bool {
            composer.files.contains { $0.staged == nil || $0.plan == nil }
        }
        let limit = Date().addingTimeInterval(20)
        while composer.files.count == files.count && waiting(), Date() < limit {
            try? await Task.sleep(for: .milliseconds(50))
        }
        guard composer.files.count == files.count, composer.fileTotal != nil, !waiting(),
            composer.files.contains(where: { !$0.holds })
        else {
            let left = composer.files.map(\.name).joined(separator: ", ")
            let note =
                composer.files.map {
                    "\($0.name): \($0.state) \($0.plan?.short ?? $0.plan?.facts ?? "")"
                }.joined(separator: "; ") as String?
            return "the tray holds \(left.isEmpty ? "nothing" : left): "
                + (composer.statusHint ?? "no words") + (note.map { " (\($0))" } ?? "")
        }
        return nil
    }

    /// The update a host sends for a message that carried `files` (FakeHost only).
    static func sentCell(_ session: SessionModel, _ files: [URL]) -> SessionUpdate {
        let index = (session.transcript.cells.map(\.index).max() ?? -1) + 1
        let cards = files.enumerated().map { i, url -> FileCard in
            let image = url.pathExtension == "png"
            return FileCard(
                n: i + 1, handle: "#90.f\(i + 1)", blob: String(repeating: "\(i)", count: 64),
                name: url.lastPathComponent, kind: image ? .image : .pdf,
                facts: image ? "640 × 400" : "PDF · 12 pages", thumb: image ? url.path : nil,
                width: image ? 640 : nil, height: image ? 400 : nil)
        }
        return SessionUpdate(
            id: session.id, seq: session.seq + 1,
            cells: [
                .put(
                    Cell(
                        index: index, version: 1, kind: .user, text: "Compare the two pictures.",
                        handle: "#90", files: cards))
            ])
    }

    /// A drag of two files enters the chat area, as its drop target reports it, then
    /// leaves; once `settle_ms` has passed nothing may change.
    func attachDropCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        try? await Task.sleep(for: Self.settle)
        let composer = session.composer
        composer.dragging(["/tmp/low-drop/shot.png", "/tmp/low-drop/report.pdf"])
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.baseMs))
        let words = composer.statusHint
        composer.dragging(nil)
        guard words == "Drop to attach 2 files" else {
            return SelfTestCase(
                name: "attach_drop", problem: "the drag said \(words ?? "nothing")")
        }
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.settleMs))
        try? await Task.sleep(for: Self.settle)
        return await hold()
    }

    /// The case's files, written afresh into a folder of the case's own under the
    /// temporary folder: `shot.png` (640 x 400), `report.pdf` (two pages) and `notes.md`.
    static func attachFiles(
        named names: [String] = ["shot.png", "report.pdf", "notes.md"], folder: String = "tray"
    ) throws -> [URL] {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(
            "low-selftest-attach-\(ProcessInfo.processInfo.processIdentifier)-\(folder)",
            isDirectory: true)
        try? FileManager.default.removeItem(at: dir)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let png = dir.appendingPathComponent(names[0])
        let pdf = dir.appendingPathComponent(names[1])
        let md = dir.appendingPathComponent(names[2])
        try picture(640, 400).write(to: png)
        if md.pathExtension == "png" {
            try picture(400, 640).write(to: md)
            try document(pages: 12).write(to: pdf)
            return [png, pdf, md]
        }
        try document(pages: 12).write(to: pdf)
        try Data(
            (["# Notes", ""] + (1...40).map { "- Item \($0): the parser keeps its place." })
                .joined(separator: "\n").utf8
        ).write(to: md)
        return [png, pdf, md]
    }

    /// A PNG of a soft two-colour gradient.
    static func picture(_ width: Int, _ height: Int) -> Data {
        let space = CGColorSpaceCreateDeviceRGB()
        guard
            let ctx = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
            let gradient = CGGradient(
                colorsSpace: space,
                colors: [
                    CGColor(red: 0.23, green: 0.29, blue: 0.42, alpha: 1),
                    CGColor(red: 0.35, green: 0.29, blue: 0.43, alpha: 1),
                ] as CFArray, locations: [0, 1])
        else { return Data() }
        ctx.drawLinearGradient(
            gradient, start: .zero, end: CGPoint(x: width, y: height), options: [])
        guard let image = ctx.makeImage() else { return Data() }
        let rep = NSBitmapImageRep(cgImage: image)
        return rep.representation(using: .png, properties: [:]) ?? Data()
    }

    /// A PDF of `pages` pages of text.
    static func document(pages: Int) -> Data {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 595, height: 842)
        guard let consumer = CGDataConsumer(data: data),
            let ctx = CGContext(consumer: consumer, mediaBox: &box, nil)
        else { return Data() }
        for page in 1...pages {
            ctx.beginPDFPage(nil)
            let text = NSAttributedString(
                string: "Report, page \(page)\n\n"
                    + String(
                        repeating: "The retry step cut failed uploads by a third. Each client "
                            + "now waits before it sends a chunk again, and the queue keeps "
                            + "its place. ", count: 8),
                attributes: [.font: NSFont.systemFont(ofSize: 18)])
            let line = CTFramesetterCreateWithAttributedString(text)
            let frame = CTFramesetterCreateFrame(
                line, CFRange(location: 0, length: text.length),
                CGPath(rect: CGRect(x: 60, y: 60, width: 475, height: 722), transform: nil), nil)
            CTFrameDraw(frame, ctx)
            ctx.endPDFPage()
        }
        ctx.closePDF()
        return data as Data
    }
}
