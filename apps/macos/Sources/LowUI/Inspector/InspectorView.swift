import LowModels
import LowProtocol
import SwiftUI

/// The inspector (ui-spec 6.1.5): four tabs, Review, Plan, Context and Model, over the
/// selected tab's panel. Narrower than 340 the tabs show their icons only. On Review the
/// tab bar ends in the "Review mode" toggle, which opens the tab at the window's size (the
/// diff side by side from 900 wide); Esc returns. The rewind dialog (6.10) is presented
/// from here while it is open.
public struct InspectorView: View {
    let model: InspectorModel
    /// The session's approvals: in plan mode the Plan tab offers the plan card's two
    /// approve buttons while a plan waits.
    let approvals: ApprovalsModel?
    @State private var width = Tokens.Layout.inspectorDefault
    /// The session whose inspector is on screen: the view stays when another session is
    /// selected, so the models are told in turn.
    @State private var shown: InspectorModel?
    @Environment(\.look) private var look

    public init(model: InspectorModel, approvals: ApprovalsModel? = nil) {
        self.model = model
        self.approvals = approvals
    }

    /// The tabs and their badges (8.3: "Changes, Plan, Context, Model"; the badge as
    /// "2 files", "3 of 5").
    static func tabs(_ model: InspectorModel) -> [TabItem<InspectorTab>] {
        [
            TabItem(
                .changes, A11y.review, icon: .diff, badge: model.changesBadge,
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
        case .changes: A11y.review
        case .plan: A11y.plan
        case .context: A11y.context
        case .model: A11y.model
        }
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                TabBar(
                    A11y.inspector,
                    selection: Binding(get: { model.tab }, set: { model.show($0) }),
                    tabs: InspectorView.tabs(model),
                    iconsOnly: width < Tokens.Layout.inspectorIconTabsBelow)
                if InspectorView.hasReviewMode(model) {
                    IconButton(
                        .inspector, name: A11y.reviewMode,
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
                    switch model.tab {
                    case .changes: ChangesPanel(model: model, width: width, isReviewMode: false)
                    case .plan: PlanPanel(model: model, approvals: approvals)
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
        .sheet(
            isPresented: Binding(
                get: { model.reviewMode && model.isShown }, set: { model.setReviewMode($0) })
        ) {
            ReviewModeSheet(model: model)
        }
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

/// Review mode (plan-frontier 5.2): the Review tab at the window's size, side by side from
/// 900 wide. Esc and the toggle return.
struct ReviewModeSheet: View {
    let model: InspectorModel
    @State private var width: CGFloat = 1000
    @Environment(\.look) private var look

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.Space.sp8) {
                LowIcon(.diff, size: .small).foregroundStyle(look.color(.textMuted))
                Text(A11y.review)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: Tokens.Space.sp8)
                Text("Esc returns")
                    .lowFont(.small)
                    .foregroundStyle(look.color(.quiet))
                IconButton(
                    .inspector, name: A11y.reviewMode,
                    isOn: Binding(get: { model.reviewMode }, set: { model.setReviewMode($0) }),
                    size: .small)
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .frame(height: look.scaled(40))
            .overlay(alignment: .bottom) { CardDivider() }
            ChangesPanel(model: model, width: width, isReviewMode: true)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .frame(minWidth: 720, idealWidth: 1100, minHeight: 480, idealHeight: 760)
        .background(look.color(.background))
        .background(WidthReader(width: $width))
        .onExitCommand { model.setReviewMode(false) }
    }
}

extension InspectorView {
    /// The tab bar shows "Review mode" on the Review tab with changes.
    static func hasReviewMode(_ model: InspectorModel) -> Bool {
        model.tab == .changes && !model.changes.isEmpty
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
