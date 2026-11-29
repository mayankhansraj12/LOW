import LowModels
import LowProtocol
import SwiftUI

/// The composer (ui-spec 5.17), in the transcript's column: messages waiting for the turn
/// to end, the plan strip, and the box. The box holds the text (an `NSTextView`) and the
/// control row: add, mode, model and effort, then Stop and Send. While a local model reads
/// the prompt a thin progress line lies on its top edge; the completion popup opens above
/// it.
public struct ComposerView: View {
    let model: ComposerModel
    @Environment(\.look) private var look

    public init(model: ComposerModel) {
        self.model = model
    }

    public var body: some View {
        let controls = model.controls
        DockColumn {
            VStack(alignment: .leading, spacing: 0) {
                if !model.queued.isEmpty {
                    QueuedRows(
                        rows: model.queued,
                        takeBack: model.hostQueue ? { [model] in model.unqueue($0) } : nil
                    )
                    .padding(.bottom, Tokens.Space.sp6)
                }
                if let strip = model.planStrip {
                    PlanStrip(strip: strip) { model.openPlan() }
                        .padding(.horizontal, Tokens.Space.sp12)
                }
                box(controls)
            }
        }
        .task(id: model.model) { await model.loadModels() }
    }

    /// The Allow everything rail's height: 2 pt.
    static let railHeight: CGFloat = 2

    /// 8 [6]: between the text and the control row, and around the row.
    private var gap: CGFloat {
        look.density == .compact ? Tokens.Space.sp6 : Tokens.Space.sp8
    }

    private func box(_ controls: ComposerControls) -> some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.xl, style: .continuous)
        return VStack(alignment: .leading, spacing: 0) {
            ComposerTextView(
                model: model, text: model.draft, revision: model.revision,
                focusRequest: model.focusRequest, isEnabled: controls.enabled,
                placeholder: controls.placeholder, look: look
            )
            .padding(.horizontal, 14)
            .padding(.top, look.size.composerPad)
            .padding(.bottom, gap)
            HStack(spacing: Tokens.Space.sp2) {
                AddButton(model: model)
                ModePicker(model: model)
                ModelPicker(model: model)
                if model.effortChoices != nil { EffortPicker(model: model) }
                if model.usesChatGPTPlan {
                    ChatGPTPlanBadge { [model] in model.openUsage() }
                        .padding(.leading, Tokens.Space.sp6)
                }
                Spacer(minLength: Tokens.Space.sp8)
                SendStopButtons(
                    controls: controls, send: { [model] in model.submit() },
                    stop: { [model] in model.stopTurn() })
            }
            .frame(height: look.size.control)
            .padding(.horizontal, gap)
            .padding(.bottom, gap)
            .disabled(!controls.enabled)
        }
        // The 1 pt outline is outside the content: one line is 1 + 12 + 22 + 8 + 28 + 8 + 1.
        .padding(Tokens.Stroke.hairline)
        .background(shape.fill(look.color(.surface)))
        .overlay {
            shape.strokeBorder(
                look.color(model.isFocused ? .borderStrong : .border),
                lineWidth: Tokens.Stroke.hairline)
        }
        .overlay(alignment: .top) {
            // Allow everything: a 2 pt `warning` rail on the box's top edge, inset by the
            // corner radius (plan-frontier 3.1.3), as the egui composer draws it.
            if model.mode == .allowAll {
                Capsule()
                    .fill(look.color(.warning))
                    .frame(height: ComposerView.railHeight)
                    .padding(.horizontal, Tokens.Radius.xl)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .overlay {
            // Files dragged over the box: a 2 pt dashed `accent` line 4 inside its edge (7.4).
            if model.dropCount > 0 {
                RoundedRectangle(
                    cornerRadius: Tokens.Radius.xl - Tokens.Space.sp4, style: .continuous
                )
                .strokeBorder(
                    look.color(.accent),
                    style: StrokeStyle(lineWidth: Tokens.Stroke.focus, dash: [6, 4])
                )
                .padding(Tokens.Space.sp4)
                .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .top) {
            if let reading = model.reading {
                ProgressBar(
                    ChatStatusLine.of(.reading(reading), elapsed: 0).text,
                    value: Double(reading.processed) / Double(reading.total), thin: true
                )
                .padding(.horizontal, Tokens.Space.sp12)
                .offset(y: -Tokens.Stroke.hairline)
                .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .top) {
            if let completion = model.completion, completion.isVisible {
                // Anchored to the box's top edge and growing upwards, 6 above it.
                Color.clear
                    .frame(height: 0)
                    .overlay(alignment: .bottomLeading) {
                        CompletionPopup(
                            completion: completion,
                            select: { [model] in model.selectCompletion($0) },
                            accept: { [model] in
                                model.acceptCompletion($0)
                                model.requestFocus()
                            }
                        )
                        .padding(.bottom, Tokens.Space.sp6)
                    }
            }
        }
    }
}
