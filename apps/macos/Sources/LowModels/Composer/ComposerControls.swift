import Foundation

// The composer's placeholder and buttons for each situation (ui-spec 5.17), as
// `low_view::format::composer` decides them, so both apps say the same.

/// What the composer is for at the moment.
public struct ComposerSituation: Hashable, Sendable {
    /// The session has no turns yet.
    public var newSession: Bool
    /// A turn is running.
    public var running: Bool
    /// The model asked a question that waits for an answer.
    public var question: Bool
    /// The permission mode is Plan.
    public var planMode: Bool
    /// Why the composer cannot be used now ("Set up a model to start"): no model, the
    /// engine is down, or the session is open elsewhere.
    public var disabled: String?
    /// What is typed.
    public var text: String
    /// Files wait to go with the message (plan-attachments 7.3): it may be sent without
    /// text.
    public var hasFiles: Bool
    /// A file is being read or waits for a choice: Send is off, and its tooltip says which
    /// ("Waiting for report.pdf", "Choose how to send manual.pdf").
    public var filesWait: String?

    public init(
        newSession: Bool = false, running: Bool = false, question: Bool = false,
        planMode: Bool = false, disabled: String? = nil, text: String = "",
        hasFiles: Bool = false, filesWait: String? = nil
    ) {
        self.hasFiles = hasFiles
        self.filesWait = filesWait
        self.newSession = newSession
        self.running = running
        self.question = question
        self.planMode = planMode
        self.disabled = disabled
        self.text = text
    }
}

/// The Send button (5.17).
public struct ComposerSendButton: Hashable, Sendable {
    public var enabled: Bool
    /// Its accessible name: "Send", or "Remember" for a `# ` note.
    public var name: String
    public var tooltip: String

    public init(enabled: Bool, name: String, tooltip: String) {
        self.enabled = enabled
        self.name = name
        self.tooltip = tooltip
    }
}

/// The composer's placeholder and buttons (5.17).
public struct ComposerControls: Hashable, Sendable {
    /// In `text_muted`; it says what Enter will do.
    public var placeholder: String
    /// The box takes text.
    public var enabled: Bool
    /// The Stop button shows.
    public var stop: Bool
    /// The Send button, when it shows.
    public var send: ComposerSendButton?
    /// The status line says this instead of its own text ("Enter saves this line to
    /// LOW.md").
    public var hint: String?

    /// The placeholder and buttons of 5.17 for a situation. When several hold, a disabled
    /// composer wins, then a question, a running turn, Plan mode, a new session.
    public static func of(_ s: ComposerSituation) -> ComposerControls {
        let placeholder: String =
            if let reason = s.disabled {
                reason
            } else if s.question {
                "Type your answer"
            } else if s.running {
                "Add a message: it is sent when this turn ends"
            } else if s.planMode {
                "Describe what to plan. Nothing is changed in this mode."
            } else if s.newSession {
                "Ask LOW to explain, change or run something"
            } else {
                "Reply, or type / for commands and @ for files"
            }
        let enabled = s.disabled == nil
        let typed = !s.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let note = s.text.hasPrefix("# ") && typed
        // Files alone are a message, except as the answer to a question.
        let hasText = typed || (s.hasFiles && !s.question)
        let name = note ? "Remember" : "Send"
        // A file being read or waiting for a choice holds the message.
        let wait = s.question ? nil : s.filesWait
        var send: ComposerSendButton? =
            switch (s.running, hasText) {
            case (true, false): nil
            case (true, true):
                ComposerSendButton(
                    enabled: enabled, name: name, tooltip: "Send when this turn ends")
            case (false, _):
                ComposerSendButton(enabled: enabled && hasText, name: name, tooltip: name)
            }
        if let wait, send != nil {
            send?.enabled = false
            send?.tooltip = wait
        }
        return ComposerControls(
            placeholder: placeholder, enabled: enabled, stop: s.running && enabled, send: send,
            hint: note && enabled ? "Enter saves this line to LOW.md" : nil)
    }
}
