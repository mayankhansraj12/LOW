import LowModels
import LowProtocol
import SwiftUI

/// The inspector (ui-spec 6.1.5): four tabs, Changes, Plan, Context and Model, over the
/// selected tab's panel. Narrower than 340 the tabs show their icons only. The rewind
/// dialog (6.10) is presented from here while it is open.
public struct InspectorView: View {
    let model: InspectorModel
    @State private var width = Tokens.Layout.inspectorDefault
    /// The session whose inspector is on screen: the view stays when another session is
    /// selected, so the models are told in turn.
    @State private var shown: InspectorModel?
    @Environment(\.look) private var look

    public init(model: InspectorModel) {
        self.model = model
    }

    /// The tabs and their badges (8.3: "Changes, Plan, Context, Model"; the badge as
    /// "2 files", "3 of 5").
    static func tabs(_ model: InspectorModel) -> [TabItem<InspectorTab>] {
        [
            TabItem(
                .changes, A11y.changes, icon: .diff, badge: model.changesBadge,
                badgeValue: model.changesBadgeValue, shortcut: .changes),
            TabItem(
                .plan, A11y.plan, icon: .plan, badge: model.planBadge,
                badgeValue: model.planBadgeValue),
            TabItem(.context, A11y.context, icon: .context),
            TabItem(.model, A11y.model, icon: .chip),
        ]
    }

    /// The name of a tab's panel.
    static func label(_ tab: InspectorTab) -> String {
        switch tab {
        case .changes: A11y.changes
        case .plan: A11y.plan
        case .context: A11y.context
        case .model: A11y.model
        }
    }

    public var body: some View {
        VStack(spacing: 0) {
            TabBar(
                A11y.inspector,
                selection: Binding(get: { model.tab }, set: { model.show($0) }),
                tabs: InspectorView.tabs(model),
                iconsOnly: width < Tokens.Layout.inspectorIconTabsBelow)
            // Another tab cross-fades with the one before over `fast_ms` (plan-frontier
            // 1.7 #13); at once when motion is reduced.
            ZStack(alignment: .top) {
                Group {
                    switch model.tab {
                    case .changes: ChangesPanel(model: model, width: width)
                    case .plan: PlanPanel(model: model)
                    case .context: ContextPanel(model: model)
                    case .model: ModelPanel(model: model)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .id(model.tab)
                .transition(.opacity)
            }
            .animation(look.animation(.fast), value: model.tab)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .accessibility(
                TabBar<InspectorTab>.panelDescriptor(InspectorView.label(model.tab)),
                grouping: .contain)
        }
        .background(look.color(.background))
        .background(WidthReader(width: $width))
        .onAppear { show(model) }
        .onChange(of: ObjectIdentifier(model)) { show(model) }
        .onDisappear {
            shown?.disappeared()
            shown = nil
        }
    }

    private func show(_ model: InspectorModel) {
        if shown !== model { shown?.disappeared() }
        shown = model
        model.appeared()
    }
}

/// Reads the width of the view it is the background of.
struct WidthReader: View {
    @Binding var width: CGFloat

    var body: some View {
        GeometryReader { proxy in
            Color.clear
                .onAppear { width = proxy.size.width }
                .onChange(of: proxy.size.width) { _, new in width = new }
        }
    }
}
