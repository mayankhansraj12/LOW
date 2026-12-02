import LowModels
import LowProtocol
import SwiftUI

/// The inspector (ui-spec 6.1.5): four tabs, Review, Plan, Context and Model, and Agents in
/// a session that has had a sub-agent (plan-parallel-agents 4.3), over the selected tab's
/// panel. Narrower than 340 the tabs show their icons only. On Review the
/// tab bar ends in the "Review mode" toggle, which puts the tab in place of the chat
/// (`ReviewModeView`, hosted by `SessionScreen`); Esc returns. The rewind dialog (6.10) is presented
/// from here while it is open.
public struct InspectorView: View {
    let model: InspectorModel
    /// The session's approvals: in plan mode the Plan tab offers the plan card's two
    /// approve buttons while a plan waits.
    let approvals: ApprovalsModel?
    /// The session's sub-agents, for the Agents tab.
    let agents: AgentsModel?
    @State private var width = Tokens.Layout.inspectorDefault
    /// The session whose inspector is on screen: the view stays when another session is
    /// selected, so the models are told in turn.
    @State private var shown: InspectorModel?
    @Environment(\.look) private var look

    public init(
        model: InspectorModel, approvals: ApprovalsModel? = nil, agents: AgentsModel? = nil
    ) {
        self.model = model
        self.approvals = approvals
        self.agents = agents
    }

    /// The tabs and their badges (8.3: "Changes, Plan, Context, Model"; the badge as
    /// "2 files", "3 of 5"), and Agents last when the session has it, with its dot while a
    /// sub-agent is live (its value "live").
    static func tabs(_ model: InspectorModel) -> [TabItem<InspectorTab>] {
        model.tabs.map { tab in
            switch tab {
            case .changes:
                TabItem(
                    .changes, A11y.review, icon: .diff, badge: model.changesBadge,
                    badgeValue: model.changesBadgeValue, shortcut: .changes)
            case .plan:
                TabItem(
                    .plan, A11y.plan, icon: .plan, badge: model.planBadge,
                    badgeValue: model.planBadgeValue)
            case .context: TabItem(.context, A11y.context, icon: .context)
            case .model: TabItem(.model, A11y.model, icon: .chip)
            case .agents:
                TabItem(
                    .agents, A11y.agents, icon: .agents,
                    badgeValue: model.agentsLive ? AgentsPanel.liveValue : nil,
                    shortcut: .agents, dot: model.agentsLive)
            }
        }
    }

    /// The name of a tab's panel.
    static func label(_ tab: InspectorTab) -> String {
        switch tab {
        case .changes: A11y.review
        case .plan: A11y.plan
        case .context: A11y.context
        case .model: A11y.model
        case .agents: A11y.agents
        }
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                TabBar(
                    A11y.inspector,
                    selection: Binding(get: { model.shownTab }, set: { model.show($0) }),
                    tabs: InspectorView.tabs(model),
                    iconsOnly: width < Tokens.Layout.inspectorIconTabsBelow)
                if InspectorView.hasReviewMode(model) {
                    IconButton(
                        .expand, name: A11y.reviewMode,
                        isOn: Binding(
                            get: { model.reviewMode }, set: { model.setReviewMode($0) }),
                        size: .small
                    )
                    .padding(.horizontal, Tokens.Space.sp6)
                    .transition(.opacity)
                }
            }
            .animation(look.animation(.fast), value: InspectorView.hasReviewMode(model))
            // Another tab cross-fades with the one before over `fast_ms` (plan-frontier
            // 1.7 #13); at once when motion is reduced.
            ZStack(alignment: .top) {
                Group {
                    switch model.shownTab {
                    case .changes: ChangesPanel(model: model, width: width, isReviewMode: false)
                    case .plan: PlanPanel(model: model, approvals: approvals)
                    case .context: ContextPanel(model: model)
                    case .model: ModelPanel(model: model)
                    case .agents:
                        if let agents {
                            AgentsPanel(model: agents)
                        } else {
                            AgentsPanel.empty
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .id(model.shownTab)
                .transition(.opacity)
            }
            .animation(look.animation(.fast), value: model.shownTab)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .accessibility(
                TabBar<InspectorTab>.panelDescriptor(InspectorView.label(model.shownTab)),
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

extension InspectorView {
    /// The tab bar shows "Review mode" on the Review tab with changes.
    static func hasReviewMode(_ model: InspectorModel) -> Bool {
        model.shownTab == .changes && !model.changes.isEmpty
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
