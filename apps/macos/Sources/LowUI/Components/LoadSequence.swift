import LowProtocol
import SwiftUI

/// The four segments the load sequence draws (5.10). The host reports five stages;
/// `weights` and `setup` are both drawn as `load` (`low_view::app::models`' mapping).
public enum LoadSegment: Int, CaseIterable, Hashable, Sendable {
    case start
    case read
    case load
    case warm

    /// The segment a host stage is drawn in; an unknown stage is drawn as `start`.
    public nonisolated static func of(_ stage: LoadStage?) -> LoadSegment {
        switch stage {
        case .read: .read
        case .weights, .setup: .load
        case .warm: .warm
        case .start, .unknown, nil: .start
        }
    }
}

/// The load sequence (ui-spec 5.10): one component for a local model that is loading, in
/// the status line, the model card, the sidebar foot and the new-session state.
///
/// This is the frozen signature. Until MAC-MODELS draws the stage bar and the words of
/// `load-format.json`, it draws today's text: "Loading {model}" and the caller's detail,
/// with the spinner glyph and Cancel when the caller gives one.
///
///     LoadSequence(model: info.model, stage: info.stage, progress: info.progress,
///                  etaMs: info.etaMs, elapsed: elapsed, onCancel: cancel)
public struct LoadSequence: View {
    let model: String
    let stage: LoadStage?
    let progress: Double?
    let etaMs: Int?
    let elapsed: TimeInterval
    let detail: String
    let onCancel: (() -> Void)?
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - stage: the stage the host reported; `nil` before the first.
    ///   - progress: the share done against the last recorded load of the model, 0 to 1.
    ///   - etaMs: the time left against the same record.
    ///   - elapsed: the time since the load started, for the words without a record.
    ///   - detail: words after the model today (" · needs 2.9 of 4.4 GB").
    ///   - onCancel: shows a Cancel button.
    public init(
        model: String, stage: LoadStage? = nil, progress: Double? = nil, etaMs: Int? = nil,
        elapsed: TimeInterval = 0, detail: String = "", onCancel: (() -> Void)? = nil
    ) {
        self.model = model
        self.stage = stage
        self.progress = progress
        self.etaMs = etaMs
        self.elapsed = elapsed
        self.detail = detail
        self.onCancel = onCancel
    }

    /// The words, as today's status line writes them.
    public nonisolated static func words(model: String, detail: String) -> String {
        "Loading \(model)" + detail
    }

    /// Role, name and value (8.3): a progress indicator named "Loading {model}".
    public nonisolated static func descriptor(model: String, detail: String) -> A11yDescriptor {
        let name = A11y.loadingTemplate.replacingOccurrences(of: "{model}", with: model)
        let value = detail.trimmingCharacters(in: CharacterSet(charactersIn: " ·"))
        return A11yDescriptor(.progressIndicator, name, value: value)
    }

    public var body: some View {
        HStack(spacing: Tokens.Space.sp6) {
            LowGlyph(.spinner)
            (Text("Loading ").foregroundStyle(look.color(.textMuted))
                + Text(model).foregroundStyle(look.color(.text))
                + Text(detail).foregroundStyle(look.color(.textMuted)))
                .lowFont(.small, tabular: true)
                .lineLimit(1)
            if let onCancel {
                Spacer(minLength: Tokens.Space.sp8)
                LowButton("Cancel", variant: .ghost, size: .small, action: onCancel)
            }
        }
        .accessibility(LoadSequence.descriptor(model: model, detail: detail), grouping: .contain)
    }
}
