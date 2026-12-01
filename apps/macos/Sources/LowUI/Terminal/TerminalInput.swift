import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// Over the grid: takes the keyboard focus, keys and input methods, the pointer (a click
/// focuses, a drag selects, the wheel scrolls), the context menu and dropped files.
struct TerminalInputLayer: NSViewRepresentable {
    let model: TerminalModel
    let metrics: TermMetrics
    let keymap: Keymap
    /// Changes when the grid should take the focus (F6 to this pane).
    let focusSerial: Int
    let onFocus: @MainActor (Bool) -> Void
    let onDropTarget: @MainActor (Bool) -> Void
    let showRich: (@MainActor () -> Void)?

    func makeNSView(context: Context) -> TerminalInputView {
        let view = TerminalInputView()
        update(view)
        view.appliedFocus = focusSerial
        return view
    }

    func updateNSView(_ view: TerminalInputView, context: Context) {
        update(view)
        if view.appliedFocus != focusSerial {
            view.appliedFocus = focusSerial
            view.takeFocus()
        }
    }

    private func update(_ view: TerminalInputView) {
        view.model = model
        view.metrics = metrics
        view.keymap = keymap
        view.onFocus = onFocus
        view.onDropTarget = onDropTarget
        view.showRich = showRich
    }

    static func dismantleNSView(_ view: TerminalInputView, coordinator: ()) {
        view.stop()
    }
}

/// The grid's AppKit side. While it is the window's first responder, a monitor of the
/// window's key presses gives it every key before the menus, buttons and other monitors
/// see it, except the app's (`TermKeys.route`), which go on as usual.
final class TerminalInputView: NSView, @preconcurrency NSTextInputClient, NSMenuItemValidation {
    var model: TerminalModel?
    var metrics = TermMetrics(fontSize: 13, lineHeight: 16)
    var keymap = Keymap() {
        didSet { if keymap != oldValue { appChords = TermKeys.appChords(keymap) } }
    }
    var onFocus: (@MainActor (Bool) -> Void)?
    var onDropTarget: (@MainActor (Bool) -> Void)?
    var showRich: (@MainActor () -> Void)?
    var appliedFocus = 0

    private var appChords = TermKeys.appChords(Keymap())
    private var monitor: Any?
    private var observers: [NSObjectProtocol] = []
    private var marked = ""
    /// Inside a key press handed to the input method with nothing composed before it.
    private var typingKey = false
    private var dragStart: TermCursor?
    private var reported: Bool?

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    // MARK: Focus

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        stop()
        guard let window else { return }
        start(window)
        // The terminal view starts with the focus in the grid (7.2).
        DispatchQueue.main.async { [weak self] in self?.takeFocus() }
    }

    func takeFocus() {
        guard let window else { return }
        window.makeFirstResponder(self)
        report()
    }

    override func becomeFirstResponder() -> Bool {
        DispatchQueue.main.async { [weak self] in self?.report() }
        return true
    }

    override func resignFirstResponder() -> Bool {
        DispatchQueue.main.async { [weak self] in self?.report() }
        return true
    }

    private var hasFocus: Bool {
        guard let window else { return false }
        return window.isKeyWindow && window.firstResponder === self
    }

    private func report() {
        let now = hasFocus
        guard now != reported else { return }
        reported = now
        onFocus?(now)
    }

    private func start(_ window: NSWindow) {
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            // Local monitors run on the main thread, before the window sees the event.
            let taken = MainActor.assumeIsolated { () -> Bool in
                guard let self, let window = self.window, event.window === window,
                    window.firstResponder === self
                else { return false }
                return self.handle(event)
            }
            return taken ? nil : event
        }
        let center = NotificationCenter.default
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
            observers.append(
                center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.report() }
                })
        }
        registerForDraggedTypes([.fileURL])
    }

    func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        observers = []
    }

    // MARK: Keys

    /// Give a key press to the terminal program; false when it is the app's.
    func handle(_ event: NSEvent) -> Bool {
        guard let model else { return false }
        guard let press = TermPress(event: event) else {
            // A key with no name of ours (a bare dead key): the input method may want it.
            guard !event.modifierFlags.contains(.command) else { return false }
            compose(event)
            return true
        }
        switch TermKeys.route(press, composing: !marked.isEmpty, appChords: appChords) {
        case .app:
            return false
        case .key(let key):
            model.input(.key(key))
            return true
        case .text:
            compose(event)
            return true
        }
    }

    private func compose(_ event: NSEvent) {
        typingKey = marked.isEmpty
        defer { typingKey = false }
        if inputContext?.handleEvent(event) != true { interpretKeyEvents([event]) }
    }

    override func keyDown(with event: NSEvent) {
        // Reached only by the app's keys the menus did not take on the way.
        guard !handle(event) else { return }
        if NSApp.mainMenu?.performKeyEquivalent(with: event) == true { return }
        super.keyDown(with: event)
    }

    // MARK: Text input

    func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        let typed = typingKey && marked.isEmpty
        marked = ""
        model?.composing = ""
        if let input = TermKeys.committed(text, typed: typed) { model?.input(input) }
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        marked = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        model?.composing = marked
    }

    func unmarkText() {
        guard !marked.isEmpty else { return }
        let text = marked
        marked = ""
        model?.composing = ""
        model?.input(.text(text))
    }

    override func doCommand(by selector: Selector) {
        // Named keys went to the terminal program already; nothing else to do, no beep.
    }

    func selectedRange() -> NSRange { NSRange(location: marked.utf16.count, length: 0) }

    func markedRange() -> NSRange {
        marked.isEmpty
            ? NSRange(location: NSNotFound, length: 0)
            : NSRange(location: 0, length: marked.utf16.count)
    }

    func hasMarkedText() -> Bool { !marked.isEmpty }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?)
        -> NSAttributedString?
    { nil }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    /// Where the input method puts its candidates: under the cursor's cell.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        let cursor = model?.cursor ?? TermCursor(x: 0, y: 0)
        let cell = gridRect(cursor)
        guard let window else { return cell }
        return window.convertToScreen(convert(cell, to: nil))
    }

    func characterIndex(for point: NSPoint) -> Int { 0 }

    // MARK: Pointer

    private func gridRect(_ cell: TermCursor) -> NSRect {
        NSRect(
            x: TermGeometry.inset + Double(cell.x) * metrics.cellWidth,
            y: TermGeometry.inset + Double(cell.y) * metrics.cellHeight,
            width: metrics.cellWidth, height: metrics.cellHeight)
    }

    private func cell(at event: NSEvent) -> TermCursor {
        let p = convert(event.locationInWindow, from: nil)
        let cols = max(model?.cols ?? 1, 1)
        let rows = max(model?.rows ?? 1, 1)
        let x = Int(((p.x - TermGeometry.inset) / metrics.cellWidth).rounded(.down))
        let y = Int(((p.y - TermGeometry.inset) / metrics.cellHeight).rounded(.down))
        return TermCursor(x: min(max(x, 0), cols - 1), y: min(max(y, 0), rows - 1))
    }

    override func mouseDown(with event: NSEvent) {
        takeFocus()
        let at = cell(at: event)
        dragStart = at
        model?.selection = nil
        // A click ends the launch animation while it plays.
        model?.click(at)
    }

    override func mouseDragged(with event: NSEvent) {
        guard let dragStart else { return }
        model?.selection = TermSelection(anchor: dragStart, head: cell(at: event))
    }

    override func mouseUp(with event: NSEvent) {
        dragStart = nil
    }

    override func scrollWheel(with event: NSEvent) {
        // With Cmd or Ctrl the wheel is not the transcript's.
        guard event.modifierFlags.intersection([.command, .control]).isEmpty else {
            super.scrollWheel(with: event)
            return
        }
        model?.scroll(
            lines: TermGeometry.wheelLines(
                delta: Double(event.scrollingDeltaY), precise: event.hasPreciseScrollingDeltas,
                cellHeight: metrics.cellHeight))
    }

    // MARK: Copy, paste, select all; the context menu (7.5)

    @objc func copy(_ sender: Any?) {
        model?.copySelection()
    }

    @objc func paste(_ sender: Any?) {
        model?.pasteClipboard()
    }

    @objc override func selectAll(_ sender: Any?) {
        model?.selectAll()
    }

    @objc func switchToRich(_ sender: Any?) {
        showRich?()
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)): model?.selectedText != nil
        case #selector(paste(_:)): model?.canPaste ?? false
        case #selector(switchToRich(_:)): showRich != nil
        default: true
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        takeFocus()
        let menu = NSMenu()
        for (title, action) in TerminalMenu.items {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            menu.addItem(item)
        }
        return menu
    }

    // MARK: Dropped files

    private func files(_ info: NSDraggingInfo) -> [URL] {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        return info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: options)
            as? [URL] ?? []
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        guard !files(sender).isEmpty else { return [] }
        onDropTarget?(true)
        return .copy
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        onDropTarget?(false)
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        onDropTarget?(false)
        let paths = files(sender).map(\.path)
        guard !paths.isEmpty else { return false }
        model?.mention(paths)
        takeFocus()
        return true
    }

    // MARK: Accessibility (8.4): one text area whose value is the visible screen

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityLabel() -> String? { A11y.terminalView }
    override func accessibilityValue() -> Any? { model?.text ?? "" }
}

/// The grid's context menu (7.5): Copy · Paste · Select all · Switch to the rich view.
enum TerminalMenu {
    static let titles = ["Copy", "Paste", "Select all", "Switch to the rich view"]

    @MainActor static var items: [(String, Selector)] {
        zip(
            titles,
            [
                #selector(TerminalInputView.copy(_:)), #selector(TerminalInputView.paste(_:)),
                #selector(TerminalInputView.selectAll(_:)),
                #selector(TerminalInputView.switchToRich(_:)),
            ]
        ).map { ($0, $1) }
    }
}
