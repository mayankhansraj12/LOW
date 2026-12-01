import AppKit
import LowModels
import SwiftUI

/// The keys the composer's text takes itself (5.17), from a key press: Return and Enter,
/// Ctrl+J, Tab and Shift+Tab, Esc, Up and Down, and the digits that answer a question. Any
/// other key is the text view's own: typing, moving the caret, the system's shortcuts.
enum ComposerKeyMap {
    static let returnKey: UInt16 = 36
    static let keypadEnter: UInt16 = 76
    static let tab: UInt16 = 48
    static let escape: UInt16 = 53
    static let downArrow: UInt16 = 125
    static let upArrow: UInt16 = 126

    static func key(
        keyCode: UInt16, characters: String?, modifiers: NSEvent.ModifierFlags
    ) -> ComposerKey? {
        var mods: ComposerKeyModifiers = []
        if modifiers.contains(.shift) { mods.insert(.shift) }
        if modifiers.contains(.option) { mods.insert(.option) }
        if modifiers.contains(.control) { mods.insert(.control) }
        if modifiers.contains(.command) { mods.insert(.command) }
        switch keyCode {
        case returnKey, keypadEnter:
            return .enter(mods)
        case tab:
            guard mods.isDisjoint(with: [.command, .control, .option]) else { return nil }
            return mods.contains(.shift) ? .backtab : .tab
        case escape:
            return mods.isEmpty ? .escape : nil
        case upArrow:
            return mods.isEmpty ? .up : nil
        case downArrow:
            return mods.isEmpty ? .down : nil
        default:
            if mods == [.control], characters?.lowercased() == "j" { return .lineFeed }
            guard mods.isDisjoint(with: [.command, .control, .option]),
                let c = characters?.first, characters?.count == 1, ("1"..."9").contains(c)
            else { return nil }
            return .character(c)
        }
    }

    static func key(for event: NSEvent) -> ComposerKey? {
        key(
            keyCode: event.keyCode, characters: event.charactersIgnoringModifiers,
            modifiers: event.modifierFlags.intersection(.deviceIndependentFlagsMask))
    }
}

/// The composer's text (5.17): an `NSTextView`, since Enter, input methods and the
/// completion popup are not reliable in `TextEditor`. It reports every change of text,
/// caret and focus to the model, asks the model what each of its keys does, and takes the
/// text from the model when the model changed it (`revision`). It is one line high at
/// rest and grows to ten lines (and never above 40 % of the window), then scrolls.
struct ComposerTextView: NSViewRepresentable {
    let model: ComposerModel
    /// Read from the model in the parent's body, so that a change updates this view.
    let text: String
    let revision: Int
    let focusRequest: Int
    let isEnabled: Bool
    let placeholder: String
    let look: Look

    /// Paths of file URLs, a folder's ending in `/`.
    static func paths(_ urls: [URL]) -> [String] {
        urls.map { $0.hasDirectoryPath ? $0.path + "/" : $0.path }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model)
    }

    func makeNSView(context: Context) -> NSScrollView {
        // TextKit 1 throughout: the layout manager measures the height and the caret's line.
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        storage.addLayoutManager(layout)
        let container = NSTextContainer(
            size: NSSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)

        let textView = ComposerNSTextView(frame: .zero, textContainer: container)
        textView.coordinator = context.coordinator
        textView.isRichText = false
        textView.importsGraphics = false
        textView.allowsUndo = true
        textView.drawsBackground = false
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.minSize = .zero
        textView.maxSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.textContainerInset = .zero
        textView.isAutomaticQuoteSubstitutionEnabled = false
        textView.isAutomaticDashSubstitutionEnabled = false
        textView.isAutomaticTextReplacementEnabled = false
        textView.smartInsertDeleteEnabled = false
        textView.registerForDraggedTypes(textView.registeredDraggedTypes + [.fileURL])
        textView.setAccessibilityLabel(A11y.message)
        textView.delegate = context.coordinator

        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.borderType = .noBorder
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.documentView = textView

        let coordinator = context.coordinator
        coordinator.textView = textView
        coordinator.style(look)
        coordinator.appliedRevision = revision
        coordinator.appliedFocus = focusRequest
        coordinator.push(text: model.draft, caret: model.caret)
        textView.placeholder = placeholder
        textView.isEditable = isEnabled
        coordinator.colourCommand()
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let coordinator = context.coordinator
        guard let textView = coordinator.textView else { return }
        if coordinator.model !== model {
            // The view now shows another session's composer: take its draft whole.
            coordinator.model = model
            coordinator.appliedRevision = revision
            coordinator.appliedFocus = focusRequest
            coordinator.push(text: model.draft, caret: model.caret)
        }
        if coordinator.look != look { coordinator.style(look) }
        if textView.placeholder != placeholder { textView.placeholder = placeholder }
        if textView.isEditable != isEnabled { textView.isEditable = isEnabled }
        if coordinator.appliedRevision != revision {
            coordinator.appliedRevision = revision
            coordinator.push(text: model.draft, caret: model.caret)
        }
        coordinator.colourCommand()
        if coordinator.appliedFocus != focusRequest {
            coordinator.appliedFocus = focusRequest
            // After this update, when the view is in its window.
            DispatchQueue.main.async { [weak textView] in
                guard let textView, let window = textView.window else { return }
                window.makeFirstResponder(textView)
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context)
        -> CGSize?
    {
        guard let textView = context.coordinator.textView else { return nil }
        let width = proposal.width ?? max(nsView.frame.width, 1)
        // The window's content area, not the composer's own ancestors, so the cap does not
        // follow the composer's height.
        let window = nsView.window?.contentLayoutRect.height
        let height = ComposerTextView.height(
            of: textView, width: width, look: look, windowHeight: window)
        return CGSize(width: width, height: height)
    }

    /// The text's height at a width: one line at least, ten at most, and never above 40 %
    /// of the window's height (7.7).
    static func height(of textView: NSTextView, width: CGFloat, look: Look, windowHeight: CGFloat?)
        -> CGFloat
    {
        let line = look.size.bodyLine
        var limit = line * CGFloat(Tokens.Layout.composerMaxLines)
        if let windowHeight, windowHeight > 0 {
            limit = min(limit, max(line, (windowHeight * Tokens.Layout.composerMaxFrac).rounded()))
        }
        guard let layout = textView.layoutManager, let container = textView.textContainer else {
            return line
        }
        if container.size.width != width {
            container.size = NSSize(width: width, height: CGFloat.greatestFiniteMagnitude)
        }
        layout.ensureLayout(for: container)
        let used = max(layout.usedRect(for: container).maxY, layout.extraLineFragmentRect.maxY)
        return min(max(line, used.rounded(.up)), limit)
    }

    @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
        var model: ComposerModel
        weak var textView: ComposerNSTextView?
        var appliedRevision = 0
        var appliedFocus = 0
        var look: Look?
        /// The model's text is being put into the view: its own reports are not echoed.
        private var applying = false

        init(model: ComposerModel) {
            self.model = model
        }

        /// The text's font, colours and line height: `body` in `text`, the caret in
        /// `accent`, lines `body_line` apart.
        func style(_ look: Look) {
            self.look = look
            guard let textView else { return }
            let font = NSFont.systemFont(ofSize: look.fontSize(.body))
            let paragraph = NSMutableParagraphStyle()
            paragraph.minimumLineHeight = look.size.bodyLine
            paragraph.maximumLineHeight = look.size.bodyLine
            let natural = ceil(font.ascender - font.descender + font.leading)
            let attributes: [NSAttributedString.Key: Any] = [
                .font: font, .foregroundColor: NSColor(look.color(.text)),
                .paragraphStyle: paragraph,
                // Centre the glyphs in the line, as the placeholder and the mockups do.
                .baselineOffset: max(0, (look.size.bodyLine - natural) / 2).rounded(.down),
            ]
            textView.font = font
            textView.textColor = NSColor(look.color(.text))
            textView.insertionPointColor = NSColor(look.color(.accent))
            textView.defaultParagraphStyle = paragraph
            textView.typingAttributes = attributes
            textView.selectedTextAttributes = [
                .backgroundColor: NSColor(look.color(.selection))
            ]
            if let storage = textView.textStorage, storage.length > 0 {
                storage.setAttributes(
                    attributes, range: NSRange(location: 0, length: storage.length))
            }
            textView.placeholderAttributes = attributes.merging(
                [.foregroundColor: NSColor(look.color(.textMuted))]) { _, new in new }
            textView.needsDisplay = true
        }

        /// Put the model's text and caret into the view, as one change that can be undone.
        func push(text: String, caret: Int) {
            guard let textView, let storage = textView.textStorage else { return }
            applying = true
            defer { applying = false }
            if textView.string != text {
                let all = NSRange(location: 0, length: storage.length)
                if textView.shouldChangeText(in: all, replacementString: text) {
                    storage.replaceCharacters(
                        in: all,
                        with: NSAttributedString(
                            string: text, attributes: textView.typingAttributes))
                    textView.didChangeText()
                }
            }
            let location = min(max(caret, 0), storage.length)
            textView.setSelectedRange(NSRange(location: location, length: 0))
            textView.scrollRangeToVisible(NSRange(location: location, length: 0))
        }

        func textDidChange(_ notification: Notification) {
            guard !applying, let textView else { return }
            model.edited(textView.string, caret: textView.selectedRange().location)
            colourCommand()
        }

        /// The command the text starts with in `accent` when there is one of that name, in
        /// `warning` when there is none (as a temporary attribute: the text is unchanged).
        func colourCommand() {
            guard let textView, let layout = textView.layoutManager, let look else { return }
            let all = NSRange(location: 0, length: (textView.string as NSString).length)
            layout.removeTemporaryAttribute(.foregroundColor, forCharacterRange: all)
            guard textView.isEditable, textView.string == model.draft,
                let range = model.commandRange
            else { return }
            let colour: Color? =
                switch model.commandValidity {
                case .known?: look.color(.accent)
                case .unknown?: look.color(.warning)
                default: nil
                }
            guard let colour, NSMaxRange(range) <= all.length else { return }
            layout.addTemporaryAttribute(
                .foregroundColor, value: NSColor(colour), forCharacterRange: range)
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard !applying, let textView, textView.string == model.draft else { return }
            let caret = textView.selectedRange().location
            if caret != model.caret { model.edited(textView.string, caret: caret) }
        }

        /// A key the model may take: what it says, carried out in the view.
        func handle(_ key: ComposerKey, in textView: ComposerNSTextView) -> ComposerKeyResult {
            let lines = textView.caretLines()
            return model.key(
                key, ComposerKeyContext(caretOnFirstLine: lines.first, caretOnLastLine: lines.last))
        }

        func focusChanged(_ focused: Bool) {
            if model.isFocused != focused { model.isFocused = focused }
        }

        /// Files over the text (their URLs), or `nil` when the drag left.
        func dragged(_ urls: [URL]?) {
            model.dragging(urls.map(ComposerTextView.paths))
        }

        func dropped(_ urls: [URL]) {
            model.drop(ComposerTextView.paths(urls))
        }

        /// An image pasted, as PNG or JPEG data: it goes with the message.
        func pasted(image data: Data) {
            model.paste(image: data)
        }

        /// Text too long to insert: it goes as "Pasted text".
        func pasted(longText text: String) {
            model.paste(longText: text)
        }
    }
}

/// The composer's `NSTextView`: keys go to the model first (unless an input method is
/// composing), the placeholder is drawn where the first line goes, and dropped or pasted
/// files are attached or mentioned by the rules of plan-attachments 7.5.
final class ComposerNSTextView: NSTextView {
    weak var coordinator: ComposerTextView.Coordinator?

    var placeholder = "" {
        didSet { if placeholder != oldValue { needsDisplay = true } }
    }
    var placeholderAttributes: [NSAttributedString.Key: Any] = [:] {
        didSet { needsDisplay = true }
    }

    override func keyDown(with event: NSEvent) {
        // An input method composing (marked text) has the keys, Return and Esc included.
        guard !hasMarkedText(), let coordinator, let key = ComposerKeyMap.key(for: event) else {
            super.keyDown(with: event)
            return
        }
        switch coordinator.handle(key, in: self) {
        case .handled:
            return
        case .newline:
            insertNewlineIgnoringFieldEditor(nil)
        case .ignored:
            super.keyDown(with: event)
        case .focusNext:
            window?.selectNextKeyView(self)
        }
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { coordinator?.focusChanged(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { coordinator?.focusChanged(false) }
        return resigned
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard string.isEmpty, !hasMarkedText(), !placeholder.isEmpty else { return }
        let rect = NSRect(
            x: textContainerOrigin.x, y: textContainerOrigin.y,
            width: max(0, bounds.width - textContainerOrigin.x), height: bounds.height)
        NSAttributedString(string: placeholder, attributes: placeholderAttributes)
            .draw(with: rect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    /// Whether the caret is on the first and on the last line on screen, for Up and Down
    /// while the history is being walked.
    func caretLines() -> (first: Bool, last: Bool) {
        guard let layout = layoutManager, layout.numberOfGlyphs > 0 else { return (true, true) }
        let length = (string as NSString).length
        let caret = selectedRange().location
        func top(ofCharacter index: Int) -> CGFloat {
            let glyph = layout.glyphIndexForCharacter(at: index)
            return layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY
        }
        let trailingLine = layout.extraLineFragmentTextContainer != nil
        let caretTop =
            caret >= length && trailingLine
            ? layout.extraLineFragmentRect.minY : top(ofCharacter: min(caret, length - 1))
        let lastTop =
            trailingLine ? layout.extraLineFragmentRect.minY : top(ofCharacter: length - 1)
        return (caretTop <= top(ofCharacter: 0), caretTop >= lastTop)
    }

    // MARK: Pasting (plan-attachments 7.6)

    /// File references (copied in the Finder) go as a drop; an image and no text (a
    /// screenshot copied) is attached as "Pasted image"; text of more than 60 lines or
    /// 6,000 characters as "Pasted text"; other text, and text with an image (copied from a
    /// browser), is inserted.
    override func paste(_ sender: Any?) {
        switch ComposerNSTextView.pasteAction(NSPasteboard.general) {
        case .files(let files): coordinator?.dropped(files)
        case .image(let data): coordinator?.pasted(image: data)
        case .longText(let text): coordinator?.pasted(longText: text)
        case .text, .nothing: super.paste(sender)
        }
    }

    /// What ⌘V does with the pasteboard (plan-attachments 7.6).
    enum PasteAction: Equatable {
        case files([URL])
        case image(Data)
        case longText(String)
        case text
        case nothing
    }

    static func pasteAction(_ board: NSPasteboard) -> PasteAction {
        let files =
            board.readObjects(
                forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
            ?? []
        if !files.isEmpty { return .files(files) }
        let text = board.string(forType: .string)
        if text == nil, let data = imageData(board) { return .image(data) }
        if let text, ComposerFiles.pastesAsFile(text) { return .longText(text) }
        return text == nil ? .nothing : .text
    }

    /// Paste is on whenever ⌘V would do something: a plain-text view enables it only for
    /// text, so a screenshot (PNG or TIFF, no text) on the pasteboard left it off and ⌘V
    /// did nothing.
    override func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(paste(_:)), isEditable {
            switch ComposerNSTextView.pasteAction(NSPasteboard.general) {
            case .files, .image, .longText: return true
            case .text, .nothing: break
            }
        }
        return super.validateMenuItem(item)
    }

    /// PNG or JPEG data of the pasteboard's image; a TIFF (what a copied screenshot is) is
    /// turned into PNG.
    static func imageData(_ board: NSPasteboard) -> Data? {
        if let png = board.data(forType: .png) { return png }
        if let jpeg = board.data(forType: NSPasteboard.PasteboardType("public.jpeg")) {
            return jpeg
        }
        guard let tiff = board.data(forType: .tiff), let rep = NSBitmapImageRep(data: tiff)
        else { return nil }
        return rep.representation(using: .png, properties: [:])
    }

    // MARK: Dropped files

    private func fileURLs(_ info: NSDraggingInfo) -> [URL] {
        info.draggingPasteboard.readObjects(
            forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        let files = fileURLs(sender)
        guard !files.isEmpty else { return super.draggingEntered(sender) }
        coordinator?.dragged(files)
        return .copy
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        fileURLs(sender).isEmpty ? super.draggingUpdated(sender) : .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        coordinator?.dragged(nil)
        super.draggingExited(sender)
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let files = fileURLs(sender)
        coordinator?.dragged(nil)
        guard !files.isEmpty else { return super.performDragOperation(sender) }
        coordinator?.dropped(files)
        return true
    }

    override func concludeDragOperation(_ sender: NSDraggingInfo?) {
        coordinator?.dragged(nil)
        super.concludeDragOperation(sender)
    }
}
