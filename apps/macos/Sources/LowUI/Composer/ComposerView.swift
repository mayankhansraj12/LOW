import LowModels
import LowProtocol
import SwiftUI

/// The composer (ui-spec 5.17), in the transcript's column: the profile choice while the
/// session has no turns (F5-03), messages waiting for the turn to end, then the box. The box is one object: the plan shelf on top while the session
/// has a plan (plan-design-pass 2.3), the text (an `NSTextView`) and the control row: add,
/// mode, model and effort, then Stop and Send. While a local model reads the prompt a thin
/// progress line lies on its top edge; the completion popup opens above it.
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
                if let profiles = model.profileChoice {
                    ProfileChoice(model: model, profiles: profiles)
                        .padding(.bottom, Tokens.Space.sp8)
                }
                if !model.queued.isEmpty {
                    QueuedRows(
                        rows: model.queued,
                        takeBack: model.hostQueue ? { [model] in model.unqueue($0) } : nil,
                        sendNow: model.canSendNow ? { [model] in model.sendNow($0) } : nil
                    )
                    .padding(.bottom, Tokens.Space.sp6)
                }
                box(controls, shelf: PlanShelf.of(model.todos))
            }
        }
        .task(id: model.model) { await model.loadModels() }
        .task { await model.loadProfiles() }
    }

    /// The Allow everything rail's height: 2 pt.
    static let railHeight: CGFloat = 2

    /// The focus glow's width.
    static let glow: CGFloat = 3

    /// 8 [6]: between the text and the control row, and around the row.
    private var gap: CGFloat {
        look.density == .compact ? Tokens.Space.sp6 : Tokens.Space.sp8
    }

    private func box(_ controls: ComposerControls, shelf: PlanShelf?) -> some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.xl, style: .continuous)
        return VStack(alignment: .leading, spacing: 0) {
            if let shelf {
                PlanStrip(shelf: shelf) { model.openPlan() }
            }
            // The tray, `composer_pad` from the top and sides, and its choice rows.
            if !model.files.isEmpty {
                ComposerTray(model: model)
                    .padding(.horizontal, look.size.composerPad)
                    .padding(.top, look.size.composerPad)
                if !model.choiceRows.isEmpty {
                    ChoiceRows(model: model)
                        .padding(.horizontal, look.size.composerPad)
                        .padding(.top, gap)
                }
            }
            ComposerTextView(
                model: model, text: model.draft, revision: model.revision,
                focusRequest: model.focusRequest, isEnabled: controls.enabled,
                placeholder: controls.placeholder, look: look
            )
            .padding(.horizontal, 14)
            .padding(.top, model.files.isEmpty ? look.size.composerPad : gap)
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
        // Files dragged over the chat: the box's own content fades to 40 % (plan 7.5).
        .opacity(model.dropping == nil ? 1 : 0.4)
        .animation(look.animation(.fast), value: model.dropping == nil)
        // The 1 pt outline is outside the content: one line is 1 + 12 + 22 + 8 + 28 + 8 + 1.
        .padding(Tokens.Stroke.hairline)
        // A `raised` surface (3.7, 5.17): its fill with a 3 % gradient, a soft shadow, a
        // 1 pt `border_subtle` line and the `highlight` edge along its top.
        .background {
            let shadow = Tokens.Elevation.raised
            shape.fill(look.color(.raised))
                .overlay {
                    shape.fill(
                        LinearGradient(
                            colors: [.white.opacity(0.03), .black.opacity(0.03)],
                            startPoint: .top, endPoint: .bottom))
                }
                .shadow(
                    color: look.shadows ? look.layer(.shadow).opacity(shadow.strength) : .clear,
                    radius: shadow.blur / 2, x: shadow.x, y: shadow.y)
        }
        .overlay {
            shape.strokeBorder(
                look.color(look.palette.highContrast ? .border : .borderSubtle),
                lineWidth: Tokens.Stroke.hairline)
            shape.strokeBorder(
                LinearGradient(
                    colors: [look.layer(.highlight), .clear], startPoint: .top,
                    endPoint: .center),
                lineWidth: Tokens.Stroke.hairline
            )
            .allowsHitTesting(false)
        }
        // While its text has focus, a 3 pt `glow` ring grows in around it (`fast_ms`).
        .background {
            let ring = ComposerView.glow
            RoundedRectangle(cornerRadius: Tokens.Radius.xl + ring, style: .continuous)
                .strokeBorder(look.layer(.glow), lineWidth: ring)
                .padding(-ring)
                .scaleEffect(model.isFocused ? 1 : 0.985)
                .opacity(model.isFocused ? 1 : 0)
                .animation(look.animation(.fast), value: model.isFocused)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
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
            // Files dragged over the chat: a 2 pt dashed `accent` line 4 inside its edge, and
            // the words centred (plan-attachments 7.5).
            if let dropping = model.dropping {
                DropWords(words: dropping.words)
                    .allowsHitTesting(false)
            }
        }
        .overlay {
            if model.dropping != nil {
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
