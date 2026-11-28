import LowModels
import LowProtocol
import SwiftUI

/// The model manager, the `models` route (ui-spec 6.5): a page head `header` high with
/// "Local models" and the view switch with its counts, then a column of at most 880 with 24
/// padding and 16 between blocks: the machine card, then Installed, Catalog, Downloads or
/// Running. (Package S7.)
///
/// Esc leaves the page through `onExit`, and a finished download's "Start a session" goes
/// to `onStartSession` with the model it added; without them the key does nothing and the
/// button is not shown. Given the shell's `sidebar` state, the head starts with the sidebar
/// toggle. Left and Right on the view switch change the view.
public struct ModelsView: View {
    let model: ModelsModel
    let sidebar: Binding<Bool>?
    let onExit: (() -> Void)?
    let onStartSession: ((String) -> Void)?
    @Environment(\.look) private var look

    public init(
        model: ModelsModel, sidebar: Binding<Bool>? = nil, onExit: (() -> Void)? = nil,
        onStartSession: ((String) -> Void)? = nil
    ) {
        self.model = model
        self.sidebar = sidebar
        self.onExit = onExit
        self.onStartSession = onStartSession
    }

    public var body: some View {
        VStack(spacing: 0) {
            ModelsHead(model: model, sidebar: sidebar)
            ScrollView {
                ModelsColumn(model: model, onStartSession: onStartSession)
                    .padding(Tokens.Space.sp24)
            }
        }
        .background(look.color(.background))
        .task { await model.loadIfNeeded() }
        .onExitCommand { onExit?() }
    }
}

/// The page head, `header` high: the sidebar toggle when the shell gives its state,
/// "Local models" in `subheading`, and at the right the view switch with the views' counts.
struct ModelsHead: View {
    @Bindable var model: ModelsModel
    var sidebar: Binding<Bool>?
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            if let sidebar {
                IconButton(.sidebar, name: A11y.sidebar, isOn: sidebar, shortcut: .sidebar)
            }
            Text(ModelsWords.title)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .accessibility(ModelsOutline.title)
            Spacer(minLength: Tokens.Space.sp12)
            Segmented(
                ModelsWords.viewSwitch, selection: $model.tab,
                segments: ModelsModel.Tab.allCases.map { tab in
                    Segment(tab, tab.label, count: model.count(tab))
                })
        }
        .padding(.horizontal, Tokens.Space.sp16)
        .frame(height: look.size.header)
        .overlay(alignment: .bottom) { CardDivider() }
    }
}

/// The page's column: at most 880 wide and centred, 16 between blocks; the banner of a
/// failed call, the machine card, then the view.
struct ModelsColumn: View {
    let model: ModelsModel
    let onStartSession: ((String) -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            if let problem = model.problem {
                Banner(problem, kind: .error, onClose: model.dismissProblem)
                    .clipShape(
                        RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous))
            }
            MachineCard(model: model)
            content
        }
        .frame(maxWidth: Tokens.Layout.pageColumn, alignment: .leading)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder private var content: some View {
        if model.overview == nil {
            // The machine is being probed (5.16); after a failure the banner says why.
            if model.isLooking {
                Card(padded: true) { Skeleton(lines: 3) }
            }
        } else {
            switch model.tab {
            case .installed:
                InstalledView(model: model, onStartSession: onStartSession)
                FilesKept(folder: model.modelsFolder)
            case .catalog:
                CatalogView(model: model)
                FilesKept(folder: model.modelsFolder)
            case .downloads:
                DownloadsView(model: model, onStartSession: onStartSession)
            case .running:
                RunningView(model: model)
            }
        }
    }
}
