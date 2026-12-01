import LowModels
import LowProtocol
import SwiftUI

/// "Add a model from Hugging Face" (6.5), as the terminal and the egui app draw it: what it
/// does in one line; the field ("Hugging Face address"), one line high, scrolling sideways
/// for a long link, as wide as the dialog; under it a line that follows the typing ("✓
/// owner/name", "That isn't a Hugging Face model address", "Looking up…" with a spinner,
/// or why the lookup failed in `error`); then where to find an address, an example of each
/// form, and that only GGUF models run. Once looked up, the files as the catalog shows them
/// (`RepoFileTable`) and "Download {size}" for the one chosen. "Choose a .gguf file…" adds
/// a file instead, when the Library opened it.
///
/// It is wider than a plain dialog (`wide`), for the file table, and never wider than the
/// window less 20 on each side.
public struct HfDialog: View {
    let model: ModelsModel
    @Binding var address: String
    let lookUpOnOpen: Bool
    var onChooseFile: (() -> Void)?
    let close: () -> Void
    @State private var picked: Int?
    @Environment(\.look) private var look
    @Environment(WindowModel.self) private var window: WindowModel?

    /// - Parameters:
    ///   - lookUpOnOpen: look the address up at once (Discover's "Look up on Hugging Face").
    public init(
        model: ModelsModel, address: Binding<String>, lookUpOnOpen: Bool = false,
        onChooseFile: (() -> Void)? = nil, close: @escaping () -> Void
    ) {
        self.model = model
        self._address = address
        self.lookUpOnOpen = lookUpOnOpen
        self.onChooseFile = onChooseFile
        self.close = close
    }

    /// The dialog's width when the window has room: 560 inside its padding, for the file
    /// table's columns.
    public static let wide: CGFloat = 600

    /// The dialog's width in a window `window` wide (`nil`: not known): `wide`, less when
    /// the window is narrower than it with 20 to spare on each side; never wider than the
    /// window.
    public static func width(window: CGFloat?) -> CGFloat {
        guard let window, window > 0 else { return wide }
        let room = window - 2 * Tokens.Space.sp20
        return min(window, min(wide, max(room, Tokens.Layout.dialogW)))
    }

    public var body: some View {
        let check = model.hfCheck(address)
        let files = Self.files(model.lookup, check)
        let width = Self.width(window: window.map { CGFloat($0.width) })
        DialogShell(ModelsWords.hfTitle, message: ModelsWords.hfWhat, width: width) {
            HfForm(
                address: $address, check: check, files: files, picked: files.flatMap(chosen),
                pick: { picked = $0 }, submit: lookUp
            )
            .frame(width: DialogShell<EmptyView, EmptyView>.inner(width), alignment: .leading)
        } actions: {
            if let onChooseFile {
                // At the left edge: it takes the room the shell's spacer would share, and the
                // buttons at the right keep their own widths.
                LowButton(ModelsWords.chooseFile, variant: .ghost) { onChooseFile() }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(1)
            }
            LowButton("Cancel") { close() }
                .keyboardShortcut(.cancelAction)
                .fixedSize()
            if let files, let i = chosen(files) {
                LowButton(ModelsWords.downloadSize(files.files[i].size), variant: .primary) {
                    let file = files.files[i].file
                    close()
                    Task {
                        await model.download(files.repo, file: file)
                        model.tab = .activity
                    }
                }
                .keyboardShortcut(.defaultAction)
                .fixedSize()
            } else {
                LowButton(ModelsWords.lookUp, variant: .primary) { lookUp() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!check.canLookUp)
                    .fixedSize()
            }
        }
        .onChange(of: check.address?.spec) { picked = nil }
        .task {
            if lookUpOnOpen, check.canLookUp, model.lookup == .idle { lookUp() }
        }
    }

    /// The files of the address in the field, once looked up.
    static func files(_ lookup: ModelsModel.Lookup, _ check: HfCheck) -> RepoFiles? {
        if case .files(let asked, let files) = lookup, asked == check.address?.spec {
            return files
        }
        return nil
    }

    /// The file chosen: the user's, else the recommended one, else the first that fits.
    private func chosen(_ files: RepoFiles) -> Int? {
        if let picked, files.files.indices.contains(picked) { return picked }
        return files.recommended ?? files.files.firstIndex { $0.fit != .noFit }
    }

    /// Look up what the address names (its spec), not the text as typed.
    private func lookUp() {
        let check = model.hfCheck(address)
        guard check.canLookUp, let spec = check.address?.spec else { return }
        picked = nil
        Task { await model.lookUp(spec) }
    }
}

/// The dialog's content: the field and its line, then the help or the files.
struct HfForm: View {
    @Binding var address: String
    let check: HfCheck
    let files: RepoFiles?
    let picked: Int?
    let pick: (Int) -> Void
    let submit: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                LowField(
                    ModelsWords.hfField, text: $address, placeholder: ModelsWords.hfPlaceholder,
                    onSubmit: submit)
                HfStatusLine(check: check)
            }
            if let files {
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    Text(ModelsWords.hfPick)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                    RepoFileTable(files: files, picked: picked, pick: pick)
                }
            } else {
                HfHelp()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The line under the field (`HfCheck.line`): "Paste with ⌘V" while it is empty; "✓
/// owner/name" in `success`; "That isn't a Hugging Face model address" in `text_muted`;
/// "Looking up…" after a spinner; why a lookup failed after the `error` icon, in `error`.
struct HfStatusLine: View {
    let check: HfCheck
    @Environment(\.look) private var look

    var body: some View {
        HStack(
            alignment: check.tone == .problem ? .firstTextBaseline : .center,
            spacing: Tokens.Space.sp6
        ) {
            switch check.tone {
            case .busy:
                Spinner(.row, isAnimating: true)
            case .problem:
                LowIcon(.error, size: .small)
            case .muted, .good:
                EmptyView()
            }
            Text(text)
                .lowFont(.small)
                .lineLimit(check.tone == .problem ? nil : 1)
                .truncationMode(.middle)
                .fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(look.color(color))
        .frame(maxWidth: .infinity, minHeight: look.scaled(16), alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    /// The paste hint while the field is empty, else the check's line.
    var text: String {
        check == .empty ? ModelsWords.hfPasteHint : check.line
    }

    private var color: ColorRole {
        switch check.tone {
        case .good: .success
        case .problem: .error
        case .muted, .busy: .textMuted
        }
    }
}

/// Where to find an address: the model's page on huggingface.co, an example of each form
/// (selectable, to copy), and that only GGUF models run, in `small` `text_muted`.
struct HfHelp: View {
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            Text(ModelsWords.hfWhere)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                Text(ModelsWords.hfForExample)
                ForEach([ModelsWords.hfExampleLink, ModelsWords.hfExampleName], id: \.self) {
                    Text($0)
                        .font(look.font(.codeSmall))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                        .padding(.leading, Tokens.Space.sp12)
                }
            }
            Text(ModelsWords.hfGGUFOnly)
                .fixedSize(horizontal: false, vertical: true)
        }
        .lowFont(.small)
        .foregroundStyle(look.color(.textMuted))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
