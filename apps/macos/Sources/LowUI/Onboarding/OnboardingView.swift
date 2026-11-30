import LowModels
import LowProtocol
import SwiftUI

/// First run (ui-spec 6.3), in the main window with no sidebar: a top band with the mark,
/// the stepper and "Skip for now"; the step's column; and, after the welcome, a bottom
/// band with "Back" and the main button. Enter presses the main button; Esc goes back.
/// Below 720 of width the cards of step 2 stack.
public struct OnboardingView: View {
    let model: OnboardingModel
    @Environment(\.look) private var look

    public init(model: OnboardingModel) {
        self.model = model
    }

    public var body: some View {
        GeometryReader { proxy in
            VStack(spacing: 0) {
                OnboardingTopBand(model: model)
                switch model.step {
                case .welcome:
                    WelcomeStep(model: model)
                case .model:
                    scrolling { ModelStep(model: model, isNarrow: isNarrow(proxy)) }
                    OnboardingBottomBand(model: model)
                case .project:
                    scrolling { ProjectStepView(model: model) }
                    OnboardingBottomBand(model: model)
                }
            }
            .frame(width: proxy.size.width, height: proxy.size.height)
        }
        .background(look.color(.background))
        .onExitCommand { model.back() }
    }

    private func isNarrow(_ proxy: GeometryProxy) -> Bool {
        proxy.size.width < Tokens.Layout.onboardingStackBelow
    }

    /// The column, 32 below the band, scrolling when the window is short.
    private func scrolling(@ViewBuilder _ content: () -> some View) -> some View {
        ScrollView(.vertical) {
            content()
                .padding(.top, Tokens.Space.sp32)
                .padding(.bottom, Tokens.Space.sp24)
        }
        .frame(maxHeight: .infinity)
    }
}

/// The top band (6.3): `header` high with a `border_subtle` line below; the lockup at the
/// left, the stepper centred, a ghost "Skip for now" at the right.
struct OnboardingTopBand: View {
    let model: OnboardingModel
    @Environment(\.look) private var look

    static let skip = "Skip for now"

    var body: some View {
        HStack(spacing: 0) {
            // The brand is ink and paper: the drawn lockup, as the sidebar has it (D2-12).
            let size = BrandLockup.size(markWidth: 20)
            BrandLockupView(light: .rest)
                .frame(width: size.width, height: size.height)
                .accessibilityElement()
                .accessibilityLabel(Text(A11y.brand))
                .frame(maxWidth: .infinity, alignment: .leading)
            StepperView(model: model)
            LowButton(OnboardingTopBand.skip, variant: .ghost) {
                Task { await model.skip() }
            }
            .disabled(model.isSaving)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .padding(.leading, Tokens.Space.sp16)
        .padding(.trailing, Tokens.Space.sp8)
        .frame(height: look.size.header)
        .overlay(alignment: .bottom) { CardDivider() }
    }
}

/// The stepper (6.3): per step a circle 18 across and a label in `small` at weight 500,
/// joined by lines 24 long. Done: `check` in `accent`, outlined in `accent`; it can be
/// clicked to go back. Current: filled `accent`, its number in `on_accent`, the label
/// `text_strong`. Later: outlined in `border_strong`, `text_muted`.
struct StepperView: View {
    let model: OnboardingModel
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            ForEach(OnboardingModel.Step.allCases, id: \.self) { step in
                if step != .welcome {
                    Rectangle()
                        .fill(look.color(.border))
                        .frame(width: OnboardingMetrics.stepLine, height: Tokens.Stroke.hairline)
                        .accessibilityHidden(true)
                }
                mark(step, state: model.state(of: step))
            }
        }
        // The stepper keeps its width; the sides of the band give way first.
        .fixedSize()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(OnboardingNames.stepper(model.step))
    }

    @ViewBuilder private func mark(_ step: OnboardingModel.Step, state: OnboardingModel.StepState)
        -> some View
    {
        let label = HStack(spacing: Tokens.Space.sp6) {
            circle(step, state: state)
            Text(step.title)
                .lowFont(.small, weight: .medium)
                .lineLimit(1)
                .foregroundStyle(look.color(state == .current ? .textStrong : .textMuted))
        }
        if state == .done {
            Button {
                model.go(to: step)
            } label: {
                label.contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibility(A11yDescriptor(.button, step.title, value: "done"))
        } else {
            label.accessibility(
                A11yDescriptor(
                    .text, step.title, value: state == .current ? "current" : ""),
                grouping: .combine)
        }
    }

    private func circle(_ step: OnboardingModel.Step, state: OnboardingModel.StepState)
        -> some View
    {
        let side = look.scaled(OnboardingMetrics.stepCircle)
        return ZStack {
            switch state {
            case .done:
                Circle().strokeBorder(look.color(.accent), lineWidth: Tokens.Stroke.hairline)
                LowGlyph(.check).foregroundStyle(look.color(.accent))
            case .current:
                Circle().fill(look.color(.accent))
                Text(String(step.number))
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.onAccent))
            case .later:
                Circle().strokeBorder(look.color(.borderStrong), lineWidth: Tokens.Stroke.hairline)
                Text(String(step.number))
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
            }
        }
        .frame(width: side, height: side)
    }
}

/// The bottom band (6.3): 56 high with a line above; "Back" (secondary) and the main button
/// (primary, large), right-aligned to the column.
struct OnboardingBottomBand: View {
    let model: OnboardingModel

    var body: some View {
        VStack(spacing: 0) {
            CardDivider()
            HStack(spacing: Tokens.Space.sp8) {
                Spacer(minLength: 0)
                LowButton("Back", size: .large) { model.back() }
                    .disabled(model.isSaving)
                LowButton(
                    model.primaryTitle, variant: .primary, size: .large, isLoading: model.isSaving
                ) {
                    Task { await model.primary() }
                }
                .disabled(!model.isPrimaryEnabled && !model.isSaving)
                .keyboardShortcut(.defaultAction)
            }
            .frame(maxWidth: Tokens.Layout.onboardingColumn)
            .padding(.horizontal, Tokens.Layout.columnPadMin)
            .padding(.top, Tokens.Space.sp12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .frame(height: OnboardingMetrics.bottomBand)
    }
}
