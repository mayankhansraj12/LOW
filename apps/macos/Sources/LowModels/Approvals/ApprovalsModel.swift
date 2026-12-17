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
    /// "This pattern" for this session: the request's rules.
    case allowSession
    /// "Every bash command, this session": the whole tool (3.1.2, D7).
    case allowTool
    /// "This pattern, for this project · saved to .low/settings.toml".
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
    /// Y, A, T and N with focus on the card.
    case yes
    case always
    /// T: the whole tool for this session, when offered.
    case wholeTool
    case no
    /// Esc with focus on the card.
    case escape
    /// 1 to 9 with focus on the card.
    case digit(Int)
    /// `]` with focus on the card: the next request in the queue, without answering this
    /// one (plan-parallel-agents 4.7).
    case next
    /// `[` with focus on the card: the request before.
    case previous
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

    /// A label as the card's question: trimmed, its closing `.`, `?` or `:` replaced by
    /// one `?`. `nil` without a label (Rust `format::label_question`).
    public static func question(label: String?) -> String? {
        guard var l = label?.trimmingCharacters(in: .whitespaces) else { return nil }
        while let last = l.last, ".?:".contains(last) { l.removeLast() }
        l = l.trimmingCharacters(in: .whitespaces)
        return l.isEmpty ? nil : l + "?"
    }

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

/// The scopes an approval offers, in words (3.1.2, ui-spec 5.21): the second button names
/// the default "for this session" scope; its menu lists exactly the request's `scopes`.
/// "Always allow" is not a label any more: every grant says how long it lasts. A request
/// from an older host carries no scopes: its suggested rule (or none) stands in.
public struct ApprovalScopes: Hashable, Sendable {
    /// What the request offers, `once` included.
    public var offered: [ApprovalScope]
    /// The rules "this pattern" grants: one per segment of a compound command.
    public var rules: [String]
    /// The tool's verb: `bash`, `edit`, `mcp`.
    public var verb: String
    /// Why only "once" is offered, when it is.
    public var why: String?
    /// From an older host, which sends no scopes: its one session grant stands for
    /// "this pattern", with or without a rule.
    public var legacy: Bool

    public init(_ approval: PendingView.Approval) {
        rules = approval.rules.isEmpty ? approval.suggestedRule.map { [$0] } ?? [] : approval.rules
        legacy = approval.scopes.isEmpty
        if legacy {
            // An older host: the suggested rule for the session (and the project), or the
            // session grant it always offered.
            offered = rules.isEmpty ? [.once, .rule] : [.once, .rule, .project]
        } else {
            offered = approval.scopes
        }
        let title = approval.title.trimmingCharacters(in: .whitespaces)
        verb = String(title.split(separator: " ", maxSplits: 1).first ?? "")
        why = approval.why
    }

    public var offersRule: Bool { offered.contains(.rule) && (!rules.isEmpty || legacy) }
    public var offersTool: Bool { offered.contains(.tool) }
    public var offersProject: Bool { offered.contains(.project) && !rules.isEmpty }
    /// Only "once": the second button is gone and a line says why.
    public var onlyOnce: Bool { !offersRule && !offersTool && !offersProject }

    /// The default "for this session" scope (Mod+Shift+Enter): this pattern, else the tool.
    public var sessionDefault: ApprovalAction? {
        if offersRule { return .allowSession }
        if offersTool { return .allowTool }
        return nil
    }

    /// The line under the header when only "once" is offered.
    public var onceLine: String {
        guard let why, !why.isEmpty else { return "Asked every time" }
        return why
    }

    /// The line under the header: why only "once" is offered, or how long a session grant
    /// can last ("For this session at most: runs outside the sandbox"); `nil` when the
    /// host says nothing and more than "once" is offered.
    public var whyLine: String? {
        if onlyOnce { return onceLine }
        guard let why, !why.isEmpty else { return nil }
        return why
    }

    /// "Allow {pattern} outside the sandbox for this session", … (`low_view::words`).
    public static let grantOutside = "Allow {pattern} outside the sandbox for this session"
    public static let grantOutsideExact =
        "Allow {pattern} outside the sandbox, and this command, for this session"
    public static let grantExact = "Allow this command for this session"
    public static let grantRead = "Allow reading {path} for this session"

    /// What a session grant covers when its rules say more than a pattern of the tool:
    /// commands that may run outside the sandbox (`bash-outside(npm install*)`), one exact
    /// command line (`bash-exact(…)`), a folder or file to read (`read(/srv/data/**)`), as
    /// (lead, mono, trail): "Allow ", "npm install", " outside the sandbox for this
    /// session". `nil` for any other rules. As `low_view::format::session_grant`.
    public static func sessionGrant(_ rules: [String]) -> (
        lead: String, mono: String, trail: String
    )? {
        var outside: [String] = []
        var reads: [String] = []
        var exact = false
        for rule in rules {
            guard let open = rule.firstIndex(of: "("), rule.hasSuffix(")") else { return nil }
            let tool = rule[..<open].trimmingCharacters(in: .whitespaces)
            let inner = rule[rule.index(after: open)..<rule.index(before: rule.endIndex)]
                .trimmingCharacters(in: .whitespaces)
            switch tool {
            case "bash-outside":
                var pattern = inner
                while pattern.hasSuffix("*") { pattern.removeLast() }
                outside.append(pattern.trimmingCharacters(in: .whitespaces))
            case "bash-exact": exact = true
            case "read": reads.append(inner.hasSuffix("/**") ? String(inner.dropLast(3)) : inner)
            default: return nil
            }
        }
        // Around `{name}` in `template`: the words before, `value`, the words after.
        func split(_ template: String, _ name: String, _ value: String) -> (String, String, String)
        {
            guard let r = template.range(of: name) else { return (template, "", "") }
            return (String(template[..<r.lowerBound]), value, String(template[r.upperBound...]))
        }
        switch (outside.isEmpty, reads.isEmpty, exact) {
        case (true, false, false): return split(grantRead, "{path}", reads.joined(separator: ", "))
        case (false, true, false):
            return split(grantOutside, "{pattern}", outside.joined(separator: ", "))
        case (false, true, true):
            return split(grantOutsideExact, "{pattern}", outside.joined(separator: ", "))
        case (true, true, true): return (grantExact, "", "")
        default: return nil
        }
    }

    /// What a rule is about, without its tool and wildcard: `bash(cargo test*)` gives
    /// "cargo test", `edit(src/a/*)` gives "src/a/".
    public static func subject(_ rule: String) -> String {
        guard let open = rule.firstIndex(of: "("), rule.hasSuffix(")") else { return rule }
        var inner = String(rule[rule.index(after: open)..<rule.index(before: rule.endIndex)])
        while inner.hasSuffix("*") { inner.removeLast() }
        return inner.trimmingCharacters(in: .whitespaces)
    }

    /// The second button: the default scope in words, as (lead, mono, trail): "Allow ",
    /// "cargo test", " for this session"; "Allow edits in ", "src/a/", " for this session";
    /// "Allow every bash command this session".
    public var button: (lead: String, mono: String, trail: String) {
        if offersRule {
            // Leaving the sandbox, one exact command, a folder to read.
            if let grant = ApprovalScopes.sessionGrant(rules) { return grant }
            let subjects = rules.map(ApprovalScopes.subject).filter { !$0.isEmpty }
            let subject = subjects.joined(separator: ", ")
            if subject.isEmpty { return ("Allow for this session", "", "") }
            switch verb {
            case "edit", "write": return ("Allow edits in ", subject, " for this session")
            default: return ("Allow ", subject, " for this session")
            }
        }
        return (toolWords(sentence: true), "", "")
    }

    /// The whole tool, in words: "Every bash command, this session" in the menu; "Allow
    /// every bash command this session" on the button.
    func toolWords(sentence: Bool) -> String {
        let what: String
        switch verb {
        case "bash": what = "bash command"
        case "edit", "write": what = "edit"
        case "": what = "call"
        default: what = "\(verb) call"
        }
        return sentence ? "Allow every \(what) this session" : "Every \(what), this session"
    }

    /// The menu: exactly the offered scopes beyond "once", in words, with what each sends.
    public var menu: [(label: String, action: ApprovalAction)] {
        var out: [(String, ApprovalAction)] = []
        if offersRule {
            let label =
                rules.isEmpty
                ? "For this session" : "This pattern: " + rules.joined(separator: ", ")
            out.append((label, .allowSession))
        }
        if offersTool { out.append((toolWords(sentence: false), .allowTool)) }
        if offersProject {
            out.append(
                ("This pattern, for this project · saved to .low/settings.toml", .allowProject))
        }
        return out
    }
}

extension PendingView.Approval {
    /// The line above the title when a sub-agent asks: "From the sub-agent: Find the
    /// parser".
    public var fromLine: String? {
        agent.map { "From the sub-agent: \($0.trimmingCharacters(in: .whitespaces))" }
    }

    /// The card's question: for an MCP tool's call "MCP tool · <server>", the server in
    /// the mono font; a call the model labelled asks in its words, "Run the parser
    /// tests?"; else [`ApprovalPrompt.of(title:)`].
    public var prompt: ApprovalPrompt {
        if kind == .mcp, let server = PendingView.Approval.mcpServer(title) {
            return ApprovalPrompt(lead: "MCP tool · ", mono: server)
        }
        if let question = ApprovalPrompt.question(label: label) {
            return ApprovalPrompt(lead: question)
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
    /// The request the user stepped to ("Next request", `]`, `[`, "Review in chat"): the
    /// card shows it while it still waits, else the oldest.
    public private(set) var shown: RequestID?
    /// The from-line's link: show that sub-agent in the Agents tab, by its `task` call. Set
    /// by the app.
    @ObservationIgnored public var onShowAgent: (@MainActor (String) -> Void)?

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

    /// The card shown: the request the user stepped to while it still waits, else the first
    /// entry this client can show (`AppState::current_pending`).
    public var current: PendingView? {
        if let shown, let p = showable.first(where: { $0.id == shown.rawValue }) { return p }
        return showable.first
    }

    /// The entries this client can show, oldest first.
    private var showable: [PendingView] {
        pending.filter {
            if case .unknown = $0 { return false }
            return true
        }
    }

    /// Show the next request in the queue (or the one before), without answering the one
    /// shown. It wraps around; with one request nothing changes.
    public func step(forward: Bool) {
        let list = showable
        guard list.count > 1 else { return }
        let at = current.flatMap { c in list.firstIndex { $0.id == c.id } } ?? 0
        let next = forward ? (at + 1) % list.count : (at + list.count - 1) % list.count
        show(RequestID(list[next].id))
    }

    /// Show this request on the card ("Review in chat", "Next request").
    public func show(_ request: RequestID) {
        guard showable.contains(where: { $0.id == request.rawValue }) else { return }
        let before = current?.id
        shown = request
        if current?.id != before {
            denyFormOpen = false
            denyNote = ""
        }
    }

    /// The from-line's link: the sub-agent that asks, in the Agents tab.
    public func showAgent() {
        guard case .approval(let a)? = current, let call = a.call else { return }
        onShowAgent?(call)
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
        case (.allowTool, .approval(let a)?):
            return .approval(request: a.id, decision: .allowTool)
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
                if isPlan {
                    perform(.allowOnce)
                } else if case .approval(let a) = current,
                    let scope = ApprovalScopes(a).sessionDefault
                {
                    perform(scope)
                }
            } else {
                openDenyForm()
            }
            return true
        case .yes, .always, .wholeTool, .no:
            guard isApproval, context.cardFocused else { return false }
            var scopes: ApprovalScopes?
            if case .approval(let a) = current { scopes = ApprovalScopes(a) }
            if key == .yes {
                perform(.allowOnce)
            } else if key == .always {
                guard isPlan || scopes?.offersRule == true else { return false }
                perform(.allowSession)
            } else if key == .wholeTool {
                guard !isPlan, scopes?.offersTool == true else { return false }
                perform(.allowTool)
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
        case .next, .previous:
            guard context.cardFocused, showable.count > 1 else { return false }
            step(forward: key == .next)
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
        if let s = shown, !new.contains(where: { $0.id == s.rawValue }) { shown = nil }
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
