import Foundation

extension OnboardingModel {
    /// An API key while it is typed. It is sent to the host once (to check it, then to
    /// store it) and dropped as soon as it is stored or no longer needed. It never prints:
    /// its description and its mirror hide the text, as `low_view::app::ApiKey` does.
    public struct Secret: Hashable, Sendable, CustomStringConvertible,
        CustomDebugStringConvertible, CustomReflectable
    {
        /// What was typed or pasted.
        public var text: String

        public init(_ text: String = "") {
            self.text = text
        }

        /// Without the whitespace a paste often brings.
        public var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

        public var isBlank: Bool { trimmed.isEmpty }

        public var description: String { "Secret(***)" }
        public var debugDescription: String { description }
        public var customMirror: Mirror { Mirror(self, children: [:]) }
    }
}
