import LowModels
import LowProtocol
import SwiftUI

/// The model manager, the `models` route (ui-spec 6.5): a page head `header` high with
/// "Local models" and the view switch with its counts, then a column of at most 880 with 24
/// padding and 16 between blocks: the machine card, then Installed, Catalog, Downloads or
/// Running. (Package S7.) In the window the head is the toolbar (D13, `head: false`): the
/// shell's sidebar toggle, the title and the view switch (`ModelsHeadControls`).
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
    /// It draws its own head; the window's toolbar holds it instead.
    let head: Bool
    @Environment(\.look) private var look

    public init(
        model: ModelsModel, sidebar: Binding<Bool>? = nil, head: Bool = true,
        onExit: (() -> Void)? = nil, onStartSession: ((String) -> Void)? = nil
    ) {
        self.model = model
        self.sidebar = sidebar
        self.head = head
        self.onExit = onExit
        self.onStartSession = onStartSession
    }

    public var body: some View {
        VStack(spacing: 0) {
            if head { ModelsHead(model: model, sidebar: sidebar) }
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
    let model: ModelsModel
    var sidebar: Binding<Bool>?
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            if let sidebar { SidebarToggle(isOn: sidebar) }
            PageTitle(text: ModelsWords.title)
            Spacer(minLength: Tokens.Space.sp12)
            ModelsHeadControls(model: model)
        }
        .padding(.horizontal, Tokens.Space.sp16)
        .frame(height: look.size.header)
        .overlay(alignment: .bottom) { CardDivider() }
    }
}

/// The view switch with the views' counts: the trailing part of the page's head.
struct ModelsHeadControls: View {
    @Bindable var model: ModelsModel

    var body: some View {
        Segmented(
            A11y.localModelsView, selection: $model.tab,
            segments: ModelsModel.Tab.allCases.map { tab in
                Segment(tab, tab.label, count: model.count(tab))
            })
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
            // Until MAC-MODELS draws the Library of plan-frontier 5.4, it is the installed
            // cards with the running servers under them.
            switch model.tab {
            case .library:
                InstalledView(model: model, onStartSession: onStartSession)
                if !model.runningCards.isEmpty { RunningView(model: model) }
                FilesKept(folder: model.modelsFolder)
            case .discover:
                CatalogView(model: model)
                FilesKept(folder: model.modelsFolder)
            case .activity:
                DownloadsView(model: model, onStartSession: onStartSession)
            }
        }
    }
}
