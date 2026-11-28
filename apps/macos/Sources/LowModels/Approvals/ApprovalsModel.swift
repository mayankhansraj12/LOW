import Foundation
import LowClient
import LowProtocol
import Observation

/// What a waiting card is (5.21).
public enum ApprovalCardKind: Hashable, Sendable {
    /// A tool call that asks first.
    case approval
    /// The model leaving plan mode asks to have its plan approved (a request of kind `meta`).
    case plan
    /// The model asks the user something.
    case question
}

/// What the user does with a card (5.21).
public enum ApprovalAction: Hashable, Sendable {
    case allowOnce
    case allowSession
    /// "For this project · saved to .low/settings.toml".
    case allowProject
    /// "Deny…" or "Keep planning…": the deny form opens in place of the actions.
    case openDeny
    case cancelDeny
    /// "Deny" in the form, with what was typed (nil: nothing).
    case deny(feedback: String?)
    /// "Stop turn".
    case stop
    /// A question's option, numbered from 1.
    case option(Int)
}

/// The keys of the cards (5.21, 7.1).
public enum ApprovalKey: Hashable, Sendable {
    /// Mod+Enter.
    case allowOnce
    /// Mod+Shift+Enter.
    case allowAlways
    /// Mod+Shift+Backspace.
    case deny
    /// Y, A and N with focus on the card.
    case yes
    case always
    case no
    /// Esc with focus on the card.
    case escape
    /// 1 to 9 with focus on the card.
    case digit(Int)
}

/// Where focus is when a key arrives.
public struct ApprovalKeyContext: Hashable, Sendable {
    public var cardFocused: Bool
    public var composerFocused: Bool
    public var composerHasText: Bool
    /// A dialog or sheet is open over the window.
    public var dialogOpen: Bool

    public init(
        cardFocused: Bool = false, composerFocused: Bool = false, composerHasText: Bool = false,
        dialogOpen: Bool = false
    ) {
        self.cardFocused = cardFocused
        self.composerFocused = composerFocused
        self.composerHasText = composerHasText
        self.dialogOpen = dialogOpen
    }

    /// The user is typing: the window-wide approval keys must not take the keystroke.
    public var typing: Bool { composerFocused && composerHasText }
}

/// The question an approval card asks, built from the request's title (5.21): `edit X`
/// gives "Allow edit to X?", `write X` "Allow writing X?", `bash …` "Allow this command?",
/// `fetch …` "Allow fetching from host?", anything else "Allow title?". The path, command or
/// host is drawn in the mono font.
public struct ApprovalPrompt: Hashable, Sendable {
    public var lead: String
    /// In the mono font; empty when there is none.
    public var mono: String
    public var trail: String

    public init(lead: String, mono: String = "", trail: String = "") {
        self.lead = lead
        self.mono = mono
        self.trail = trail
    }

    public var text: String { lead + mono + trail }

    public static func of(title: String) -> ApprovalPrompt {
        let trimmed = title.trimmingCharacters(in: .whitespaces)
        let verb: Substring
        let argument: String
        if let space = trimmed.firstIndex(of: " ") {
            verb = trimmed[..<space]
            argument = trimmed[trimmed.index(after: space)...].trimmingCharacters(in: .whitespaces)
        } else {
            verb = trimmed[...]
            argument = ""
        }
        switch verb {
        case "edit" where !argument.isEmpty:
            return ApprovalPrompt(lead: "Allow edit to ", mono: argument, trail: "?")
        case "write" where !argument.isEmpty:
            return ApprovalPrompt(lead: "Allow writing ", mono: argument, trail: "?")
        case "bash":
            return ApprovalPrompt(lead: "Allow this command?")
        case "fetch" where !argument.isEmpty:
            let host = URLComponents(string: argument)?.host ?? argument
            return ApprovalPrompt(lead: "Allow fetching from ", mono: host, trail: "?")
        default:
            guard !argument.isEmpty else { return ApprovalPrompt(lead: "Allow \(trimmed)?") }
            return ApprovalPrompt(lead: "Allow \(verb) ", mono: argument, trail: "?")
        }
    }
}

extension PendingView.Approval {
    /// The line above the title when a sub-agent asks: "From the sub-agent: Find the
    /// parser".
    public var fromLine: String? {
        agent.map { "From the sub-agent: \($0.trimmingCharacters(in: .whitespaces))" }
    }

    /// The card's question: for an MCP tool's call "MCP tool · <server>", the server in
    /// the mono font; else [`ApprovalPrompt.of(title:)`].
    public var prompt: ApprovalPrompt {
        if kind == .mcp, let server = PendingView.Approval.mcpServer(title) {
            return ApprovalPrompt(lead: "MCP tool · ", mono: server)
        }
        return ApprovalPrompt.of(title: title)
    }

    /// The server of an MCP tool's call from its title, `mcp <server>:<tool>`.
    public static func mcpServer(_ title: String) -> String? {
        let trimmed = title.trimmingCharacters(in: .whitespaces)
        guard trimmed.hasPrefix("mcp ") else { return nil }
        let rest = trimmed.dropFirst(4)
        let server = (rest.split(separator: ":", maxSplits: 1).first.map(String.init) ?? "")
            .trimmingCharacters(in: .whitespaces)
        return server.isEmpty ? nil : server
    }
}

/// Approvals, plans and questions waiting for the user, and answering them (5.21). The
/// card shows the first; every answer is the engine's own `Op`, passed through
/// `session.op`.
@MainActor @Observable public final class ApprovalsModel: SessionPart {
    /// Oldest first.
    public private(set) var pending: [PendingView] = []
    /// The project folder, where commands run.
    public private(set) var cwd = ""
    /// The deny form is open in place of the actions.
    public private(set) var denyFormOpen = false
    /// What is typed in the deny form.
    public var denyNote = ""
    /// The action taken that the engine has not answered: the buttons are disabled and
    /// this one shows the spinner.
    public private(set) var answering: ApprovalAction?
    public private(set) var lastError: String?
    /// Bumped when the card should take focus: a card arrived while the composer is
    /// empty (5.21, 7.2).
    public private(set) var focusRequest = 0
    /// Bumped when the deny form's field should take focus: the form was opened by a click
    /// or by Mod+Shift+Backspace. Opened by N, focus stays on the card, so N again denies.
    public private(set) var denyFieldFocus = 0
    /// The open deny form's field takes focus when it appears.
    public private(set) var denyFocusesField = false
    /// "For this project" is offered (`Decision::AllowProject`, 11.4 D11).
    public var projectRules = true

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    @ObservationIgnored private let link: SessionLink
    @ObservationIgnored private var answeringRequest: Int?
    @ObservationIgnored private var work: [Int: Task<Void, Never>] = [:]
    @ObservationIgnored private var nextWork = 0
    @ObservationIgnored private var last: Task<Void, Never>?

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        link = SessionLink.of(session, env: env)
        link.approvals = self
    }

    /// The card shown: the first entry this client can show.
    public var current: PendingView? {
        pending.first {
            if case .unknown = $0 { return false }
            return true
        }
    }

    public var cardKind: ApprovalCardKind? {
        switch current {
        case .approval(let a)?: a.kind == .meta ? .plan : .approval
        case .ask?: .question
        case .unknown?, nil: nil
        }
    }

    /// "2 more waiting".
    public var moreWaiting: Int { max(0, pending.count - 1) }

    // MARK: - Answers

    public func decide(_ request: RequestID, _ decision: Decision) async throws {
        try await client.op(session, .approval(request: request, decision: decision))
    }

    public func answer(_ request: RequestID, _ text: String) async throws {
        try await client.op(session, .askAnswer(request: request, answer: text))
    }

    /// The engine's `Op` for an action on the current card; nil for what stays in the card.
    public func op(for action: ApprovalAction) -> Op? {
        switch (action, current) {
        case (.stop, _):
            return .interrupt
        case (.allowOnce, .approval(let a)?):
            return .approval(request: a.id, decision: .allowOnce)
        case (.allowSession, .approval(let a)?):
            return .approval(request: a.id, decision: .allowSession)
        case (.allowProject, .approval(let a)?):
            return .approval(request: a.id, decision: .allowProject)
        case (.deny(let feedback), .approval(let a)?):
            return .approval(request: a.id, decision: .deny(feedback: feedback))
        case (.option(let n), .ask(let q)?) where q.options.indices.contains(n - 1):
            return .askAnswer(request: q.id, answer: q.options[n - 1])
        default:
            return nil
        }
    }

    /// A button of the card. After an answer the buttons wait for the engine.
    public func perform(_ action: ApprovalAction) {
        guard answering == nil else { return }
        switch action {
        case .openDeny:
            guard case .approval = current else { return }
            denyFormOpen = true
            denyFocusesField = false
            denyNote = ""
            return
        case .cancelDeny:
            denyFormOpen = false
            denyNote = ""
            return
        default:
            break
        }
        guard let op = op(for: action) else { return }
        answering = action
        answeringRequest = current?.id
        run { [self] in
            do {
                try await client.op(session, op)
                // A stop is answered when the engine stops; an answer when the card leaves.
                if action == .stop { answering = nil }
            } catch {
                lastError = "\(error)"
                answering = nil
            }
        }
    }

    /// "Deny…" clicked: the form opens with focus in its field.
    public func openDenyForm() {
        perform(.openDeny)
        guard denyFormOpen else { return }
        denyFocusesField = true
        denyFieldFocus += 1
    }

    /// "Deny" in the form: with the note when one was typed.
    public func submitDeny() {
        let note = denyNote.trimmingCharacters(in: .whitespacesAndNewlines)
        perform(.deny(feedback: note.isEmpty ? nil : note))
    }

    // MARK: - Keys

    /// What a key does (5.21). The window-wide keys do nothing while the composer has focus
    /// and holds text, or a dialog is open; the letter keys and Esc only with focus on the
    /// card. Returns whether the key was taken.
    public func key(_ key: ApprovalKey, _ context: ApprovalKeyContext) -> Bool {
        guard let current, answering == nil else { return false }
        let isApproval: Bool
        let isPlan: Bool
        switch current {
        case .approval(let a):
            isApproval = true
            isPlan = a.kind == .meta
        default:
            isApproval = false
            isPlan = false
        }
        switch key {
        case .allowOnce, .allowAlways, .deny:
            guard isApproval, !context.typing, !context.dialogOpen else { return false }
            // A plan card's main button allows edits for the session (5.21).
            if key == .allowOnce {
                perform(isPlan ? .allowSession : .allowOnce)
            } else if key == .allowAlways {
                perform(isPlan ? .allowOnce : .allowSession)
            } else {
                openDenyForm()
            }
            return true
        case .yes, .always, .no:
            guard isApproval, context.cardFocused else { return false }
            if key == .yes {
                perform(.allowOnce)
            } else if key == .always {
                perform(.allowSession)
            } else if denyFormOpen {
                // N again denies without a note.
                perform(.deny(feedback: nil))
            } else {
                perform(.openDeny)
            }
            return true
        case .escape:
            guard context.cardFocused else { return false }
            perform(denyFormOpen ? .cancelDeny : .stop)
            return true
        case .digit(let n):
            guard context.cardFocused, case .ask(let q) = current, n >= 1, n <= q.options.count
            else { return false }
            perform(.option(n))
            return true
        }
    }

    // MARK: - Work

    /// Wait for the answers sent so far.
    public func settle() async {
        while let (id, task) = work.first {
            await task.value
            work[id] = nil
        }
    }

    /// Answers go out one after another, in the order they were given.
    private func run(_ body: @escaping @MainActor () async -> Void) {
        nextWork += 1
        let id = nextWork
        let previous = last
        let task = Task { [weak self] in
            await previous?.value
            await body()
            self?.work[id] = nil
        }
        work[id] = task
        last = task
    }

    // MARK: - SessionPart

    public func reset(_ state: SessionState) {
        cwd = state.cwd
        setPending(state.pending)
    }

    public func apply(_ update: SessionUpdate) {
        if let pending = update.pending { setPending(pending) }
    }

    private func setPending(_ new: [PendingView]) {
        let before = current?.id
        pending = new
        let after = current?.id
        if let request = answeringRequest, !new.contains(where: { $0.id == request }) {
            answering = nil
            answeringRequest = nil
        }
        if after != before {
            denyFormOpen = false
            denyNote = ""
            // A card that arrives takes focus unless the user is typing (5.21).
            if after != nil, link.composer?.draft.isEmpty ?? true { focusRequest += 1 }
        }
    }
}
