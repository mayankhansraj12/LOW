import LowModels
import LowProtocol
import SwiftUI

/// The model manager, the `models` route (ui-spec 6.5, plan-frontier 5.4): a page head
/// `header` high with "Local models" and the view switch with its counts, then a column
/// of at most 880 with 24 padding and 16 between blocks: the machine line, then Library,
/// Discover or Activity. A Library card opens the detail panel, `model_detail_w` (420)
/// wide, sliding in from the right over the page. In the window the head is the toolbar
/// (D13, `head: false`): the shell's sidebar toggle, the title and the view switch
/// (`ModelsHeadControls`).
///
/// Esc closes the detail panel, else leaves the page through `onExit`; a finished
/// download's "Start a session" goes to `onStartSession` with the model it added; without
/// them the key does nothing and the button is not shown. `sessionTitle` names the
/// sessions in the detail panel and `onOpenSession` opens one; without them the rows show
/// the session's id and do nothing. Given the shell's `sidebar` state, the head starts with
/// the sidebar toggle. Left and Right on the view switch change the view.
public struct ModelsView: View {
    let model: ModelsModel
    let sidebar: Binding<Bool>?
    let onExit: (() -> Void)?
    let onStartSession: ((String) -> Void)?
    let sessions: DetailSessions
    /// It draws its own head; the window's toolbar holds it instead.
    let head: Bool
    @Environment(\.look) private var look

    public init(
        model: ModelsModel, sidebar: Binding<Bool>? = nil, head: Bool = true,
        onExit: (() -> Void)? = nil, onStartSession: ((String) -> Void)? = nil,
        sessionTitle: ((SessionID) -> String?)? = nil,
        onOpenSession: ((SessionID) -> Void)? = nil
    ) {
        self.model = model
        self.sidebar = sidebar
        self.head = head
        self.onExit = onExit
        self.onStartSession = onStartSession
        sessions = DetailSessions(title: sessionTitle, open: onOpenSession)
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
        .overlay(alignment: .trailing) {
            if let card = model.detailCard {
                ModelDetailPanel(model: model, card: card, sessions: sessions)
                    .transition(.move(edge: .trailing))
            }
        }
        .animation(look.moveAnimation(.slow), value: model.detail)
        .task { await model.loadIfNeeded() }
        .onExitCommand {
            if model.detail != nil {
                model.closeDetail()
            } else {
                onExit?()
            }
        }
    }
}

/// How the detail panel names and opens the sessions using a model.
struct DetailSessions {
    var title: ((SessionID) -> String?)?
    var open: ((SessionID) -> Void)?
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
            }
        )
        // Its own width: a count that arrives later never cuts a label.
        .fixedSize()
    }
}

/// The page's column: at most 880 wide and centred, 16 between blocks; the banner of a
/// failed call, the machine line, then the view.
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
            case .library:
                LibraryView(model: model, onStartSession: onStartSession)
            case .discover:
                CatalogView(model: model)
                FilesKept(folder: model.modelsFolder)
            case .activity:
                ActivityView(model: model, onStartSession: onStartSession)
            }
        }
    }
}
