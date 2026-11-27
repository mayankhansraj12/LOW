import Foundation

/// Settings search (ui-spec 6.4): it filters by the words of sections and rows. Every word
/// of the query must start a word of the row's text, ignoring case and accents, so "mem"
/// finds "Low-memory mode" and "text size" finds "Text size".
public enum SettingsSearch {
    /// The query's words, folded; empty when the query is only spaces.
    public static func terms(_ query: String) -> [String] {
        words(query)
    }

    /// Whether every term starts a word of `text`.
    public static func matches(_ text: String, terms: [String]) -> Bool {
        guard !terms.isEmpty else { return false }
        let words = words(text)
        return terms.allSatisfy { term in words.contains { $0.hasPrefix(term) } }
    }

    /// Whether `text` matches the whole query.
    public static func matches(_ text: String, query: String) -> Bool {
        matches(text, terms: terms(query))
    }

    /// Words of letters and digits, folded to lower case without accents.
    static func words(_ text: String) -> [String] {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .split { !$0.isLetter && !$0.isNumber }
            .map(String.init)
    }
}

/// What the current query matches: the rows that take the `accent_soft` layer, and the
/// sections that keep their colour while every other one is `text_disabled`.
public struct SettingsSearchResult: Hashable, Sendable {
    /// No query: nothing is dimmed or highlighted.
    public static let none = SettingsSearchResult(isActive: false, rows: [], sections: [])

    /// A query stands.
    public var isActive: Bool
    /// The ids of the rows that match.
    public var rows: Set<String>
    /// The sections whose title or any of whose rows match.
    public var sections: Set<SettingsSection>

    public init(isActive: Bool, rows: Set<String>, sections: Set<SettingsSection>) {
        self.isActive = isActive
        self.rows = rows
        self.sections = sections
    }

    /// Search a list of rows, each an id, its section and its words.
    public init(
        query: String, rows candidates: [(id: String, section: SettingsSection, words: String)]
    ) {
        let terms = SettingsSearch.terms(query)
        guard !terms.isEmpty else {
            self = .none
            return
        }
        var rows: Set<String> = []
        var sections: Set<SettingsSection> = []
        for section in SettingsSection.allCases
        where SettingsSearch.matches(section.title, terms: terms) {
            sections.insert(section)
        }
        for row in candidates where SettingsSearch.matches(row.words, terms: terms) {
            rows.insert(row.id)
            sections.insert(row.section)
        }
        self.init(isActive: true, rows: rows, sections: sections)
    }

    /// A section without a match is drawn in `text_disabled` while the query stands.
    public func isDimmed(_ section: SettingsSection) -> Bool {
        isActive && !sections.contains(section)
    }

    /// A matching row takes the `accent_soft` layer while the query stands.
    public func isHighlighted(_ row: String) -> Bool {
        isActive && rows.contains(row)
    }
}
