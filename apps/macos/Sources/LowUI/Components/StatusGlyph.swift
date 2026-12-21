import LowProtocol
import SwiftUI

/// The nine states of a session (ui-spec 5.9), by their names in `[status]`. Each has a
/// glyph, a colour role and a word; the word is what a row's second line starts with and
/// what a screen reader says.
public enum StatusKind: String, CaseIterable, Hashable, Sendable {
    case idle
    case starting
    case running
    case needsApproval = "needs_approval"
    case asked
    case failed
    case finished
    /// Waiting for a local model another session is using (11.4, D2).
    case queued
    /// The engine process is down.
    case disconnected

    /// The state of a session from the host: its status, or `disconnected` while the host
    /// is down. A status this app does not know reads as idle.
    public init(_ status: SessionStatus, connected: Bool = true) {
        self = connected ? StatusKind(rawValue: status.rawValue) ?? .idle : .disconnected
    }

    /// The glyph; none for idle, whose column stays empty.
    public var glyph: Glyph? {
        Tokens.status[rawValue]?.glyph.flatMap(Glyph.init(rawValue:))
    }

    /// The colour of the glyph.
    public var role: ColorRole {
        Tokens.status[rawValue].flatMap { ColorRole(rawValue: $0.color) } ?? .textMuted
    }

    /// The word.
    public var word: String {
        switch self {
        case .idle: "Idle"
        case .starting: "Starting"
        case .running: "Working"
        case .needsApproval: "Needs approval"
        case .asked: "Asked a question"
        case .failed: "Failed"
        case .finished: "Finished"
        case .queued: "Queued"
        case .disconnected: "Disconnected"
        }
    }

    /// The colour of a session row's second line in this state (5.13): `text_muted`
    /// whatever the state, except "Needs approval", which stays `warning`. The glyph
    /// carries the state, once.
    public var lineRole: ColorRole {
        self == .needsApproval ? .warning : .textMuted
    }
}

/// The result of a tool call, as its row marks it (5.9, 5.20).
public enum ToolState: Hashable, Sendable, CaseIterable {
    case running
    case waiting
    case done
    case failed
    case denied
    case stopped

    /// The glyph: the spinner while running (it turns: `TurningSpinner`).
    public var glyph: Glyph {
        switch self {
        case .running: .spinner
        case .waiting: .diamondFilled
        case .done: .check
        case .failed: .cross
        case .denied, .stopped: .dash
        }
    }

    /// The colour of the glyph: the spinner in `accent` while running (5.9). Results are
    /// quiet marks (5.20): `success_quiet`, `error_quiet`.
    public var role: ColorRole {
        switch self {
        case .running: .accent
        case .waiting: .warning
        case .done: .successQuiet
        case .failed: .errorQuiet
        case .denied, .stopped: .textMuted
        }
    }
}

extension TodoStatus {
    /// The glyph of a to-do (5.24).
    public var glyph: Glyph {
        switch self {
        case .inProgress: .todoProgress
        case .done: .check
        case .pending, .unknown: .todoPending
        }
    }

    /// The colour of the glyph.
    public var glyphRole: ColorRole {
        switch self {
        case .inProgress: .accent
        case .done: .success
        case .pending, .unknown: .textMuted
        }
    }
}

/// A status glyph (5.9): 12 x 12, centred in a column 16 wide. Glyphs are still pictures,
/// except a running tool's spinner, which turns in `accent` (`TurningSpinner`) unless the
/// user asked for reduced motion; a tool's glyph pops once when its call finishes (1.7 #10). Hidden from
/// assistive technology; the row says the word.
public struct StatusGlyph: View {
    private enum Mark {
        case session(StatusKind)
        case tool(ToolState)
        case todo(TodoStatus)
    }

    private let mark: Mark
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    /// The glyph of a session's state; an empty column for idle.
    public init(_ kind: StatusKind) {
        mark = .session(kind)
    }

    /// The glyph of a tool call's result; the turning spinner while it runs.
    public init(tool: ToolState) {
        mark = .tool(tool)
    }

    /// The glyph of a to-do, 12 wide.
    public init(todo: TodoStatus) {
        mark = .todo(todo)
    }

    public var body: some View {
        // The column keeps its width when it is empty (idle).
        // Disabled (5.1): the glyph in `text_disabled`, as the text beside it.
        func role(_ role: ColorRole) -> Color { look.color(isEnabled ? role : .textDisabled) }
        return ZStack {
            Color.clear
            switch mark {
            case .session(let kind):
                if let glyph = kind.glyph {
                    LowGlyph(glyph).foregroundStyle(role(kind.role))
                }
            case .tool(let state):
                Group {
                    if state == .running {
                        TurningSpinner()
                    } else {
                        LowGlyph(state.glyph).foregroundStyle(role(state.role))
                    }
                }
                .id(state)
                .transition(.opacity)
                .modifier(Pop(trigger: state))
            case .todo(let status):
                LowGlyph(status.glyph).foregroundStyle(role(status.glyphRole))
            }
        }
        .frame(width: column, height: look.fixed.statusGlyph)
        .accessibilityHidden(true)
    }

    private var column: CGFloat {
        if case .todo = mark { return look.fixed.statusGlyph }
        return look.scaled(16)
    }
}

/// A tool's glyph that changes (a call finishing) cross-fades and pops from `pop_scale`
/// (1.15) back to 1 on `snappy` (1.7 #10); still in the reduced tier and on first show.
private struct Pop: ViewModifier {
    let trigger: ToolState
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        if look.reducesMotion {
            content
        } else {
            content
                .animation(look.animation(.fast), value: trigger)
                .keyframeAnimator(initialValue: CGFloat(1), trigger: trigger) { view, scale in
                    view.scaleEffect(scale)
                } keyframes: { _ in
                    CubicKeyframe(Tokens.Motion.popScale, duration: MotionSpeed.micro.seconds / 2)
                    SpringKeyframe(
                        1, duration: MotionSpring.snappy.response,
                        spring: Spring(
                            response: MotionSpring.snappy.response,
                            dampingRatio: MotionSpring.snappy.dampingFraction))
                }
        }
    }
}

/// The sizes of the spinner (5.9).
public enum SpinnerSize: Hashable, Sendable {
    /// 12, in rows and chips.
    case row
    /// 14, in the chat status line, in `accent`.
    case statusLine
    /// 16, in buttons and large states.
    case large

    var glyph: GlyphSize {
        switch self {
        case .row: .regular
        case .statusLine: .statusLine
        case .large: .large
        }
    }
}

/// The spinner (5.9, 3.8): the `spinner` glyph, three quarters of a ring. The chat status
/// line's animating spinner is the working indicator instead (`WorkingIndicator`): the mark
/// whose light glides, drawn by the render server; still when the user asked for reduced
/// motion; in low-memory mode the glyph stepping 45 degrees 4 times a second. Every other
/// spinner here is still; what runs turns through `TurningSpinner`. Its role is a progress
/// indicator named "Working". Remove it when nothing runs: its animation exists only while
/// it is on screen.
public struct Spinner: View {
    let size: SpinnerSize
    let isAnimating: Bool
    let isReading: Bool
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - isAnimating: in the status line, the working indicator; elsewhere the spinner
    ///     turns either way.
    ///   - isReading: a local model reads the prompt; the indicator is the same.
    public init(_ size: SpinnerSize = .row, isAnimating: Bool = false, isReading: Bool = false) {
        self.size = size
        self.isAnimating = isAnimating
        self.isReading = isReading
    }

    /// Seconds between two steps: 1/8, or 1/4 while reading or in low-memory mode.
    public static func interval(look: Look, reading: Bool) -> TimeInterval {
        1 / Double(look.spinnerFps(reading: reading))
    }

    /// The rotation in degrees at a moment: a whole number of 45-degree steps.
    public static func angle(at date: Date, interval: TimeInterval) -> Double {
        let step = Int((date.timeIntervalSinceReferenceDate / interval).rounded(.down))
        return Double(step % 8) * 45
    }

    /// Role and name (8.3).
    public nonisolated static let descriptor = A11yDescriptor(.progressIndicator, A11y.working)

    /// Whether this spinner is the working indicator.
    public var isWorkingIndicator: Bool { isAnimating && size == .statusLine }

    public var body: some View {
        Group {
            if isWorkingIndicator {
                WorkingIndicator()
            } else {
                glyph
            }
        }
        // A progress indicator named "Working" for assistive technology (8.3).
        .accessibilityRepresentation {
            ProgressView { Text(A11y.working) }
        }
    }

    /// A spinner that is not the working indicator: the still glyph (5.9: in buttons,
    /// chips and pages that load it does not turn), in `accent` in the status line.
    @ViewBuilder private var glyph: some View {
        if size == .statusLine {
            LowGlyph(.spinner, size: size.glyph).foregroundStyle(look.color(.accent))
        } else {
            LowGlyph(.spinner, size: size.glyph)
        }
    }
}
