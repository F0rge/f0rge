import Foundation

public enum TaskState: String, Sendable, Hashable, Codable, CaseIterable {
    case open, done, moved, scheduled, cancelled
}

/// What a signifier means. Tasks feed the Tasks view; modifiers stack before another mark;
/// sub-items belong to the line above.
public enum SignifierMeaning: Sendable, Hashable, Codable {
    case task(TaskState)
    case note
    case modifier
    case subItem
}

/// A line-start mark in the journal, with opaque references to example crops of the handwritten mark.
public struct Signifier: Sendable, Hashable, Codable, Identifiable {
    public var symbol: String
    public var name: String
    public var meaning: SignifierMeaning
    public var exampleCropIDs: [String]

    public var id: String { symbol }

    public init(symbol: String, name: String, meaning: SignifierMeaning, exampleCropIDs: [String] = []) {
        self.symbol = symbol
        self.name = name
        self.meaning = meaning
        self.exampleCropIDs = exampleCropIDs
    }
}

public enum DateFormat: String, Sendable, Hashable, Codable, CaseIterable {
    case dayMonthYear = "DD/MM/YYYY"
    case monthDayYear = "MM/DD/YYYY"
    case yearMonthDay = "YYYY-MM-DD"

    /// Reads a string holding only a date in this format. The result is not validated:
    /// `03/17/2026` in DD/MM/YYYY parses as month 17 so the doubt rules can flag it.
    public func parse(_ text: String) -> JournalDate? {
        func int(_ s: Substring) -> Int { Int(s) ?? 0 }
        switch self {
        case .dayMonthYear, .monthDayYear:
            guard let m = text.wholeMatch(of: /(\d{1,2})\/(\d{1,2})\/(\d{4})/) else { return nil }
            let (a, b, y) = (int(m.1), int(m.2), int(m.3))
            return self == .dayMonthYear
                ? JournalDate(year: y, month: b, day: a)
                : JournalDate(year: y, month: a, day: b)
        case .yearMonthDay:
            guard let m = text.wholeMatch(of: /(\d{4})-(\d{1,2})-(\d{1,2})/) else { return nil }
            return JournalDate(year: int(m.1), month: int(m.2), day: int(m.3))
        }
    }

    public func format(_ date: JournalDate) -> String {
        func two(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }
        switch self {
        case .dayMonthYear: return "\(two(date.day))/\(two(date.month))/\(date.year)"
        case .monthDayYear: return "\(two(date.month))/\(two(date.day))/\(date.year)"
        case .yearMonthDay: return "\(date.year)-\(two(date.month))-\(two(date.day))"
        }
    }
}

/// A calendar date as written in the journal; may be invalid (month 17) until reviewed.
public struct JournalDate: Sendable, Hashable, Codable, Comparable {
    public var year: Int
    public var month: Int
    public var day: Int

    public init(year: Int, month: Int, day: Int) {
        self.year = year
        self.month = month
        self.day = day
    }

    public var isValid: Bool {
        guard (1...12).contains(month) else { return false }
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
        let days = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1]
        return (1...days).contains(day)
    }

    public static func < (l: JournalDate, r: JournalDate) -> Bool {
        (l.year, l.month, l.day) < (r.year, r.month, r.day)
    }
}

public enum PageType: String, Sendable, Hashable, Codable, CaseIterable {
    case daily, monthlyReview, undated
}

public enum ProfileError: Error, Equatable, Sendable {
    case duplicateSymbol(String)
    case invalidSymbol(String)
}

/// How this journal is written: its signifiers, date format and page types.
public struct JournalProfile: Sendable, Hashable, Codable {
    public var signifiers: [Signifier]
    public var dateFormat: DateFormat
    public var pageTypes: [PageType]

    public init(signifiers: [Signifier], dateFormat: DateFormat = .dayMonthYear, pageTypes: [PageType] = PageType.allCases) {
        self.signifiers = signifiers
        self.dateFormat = dateFormat
        self.pageTypes = pageTypes
    }

    public static let unknownSymbol = "¿"

    /// Marks readers write in place of a profile mark: bullets for the task dot, dashes for the note dash.
    /// A profile that defines one of these symbols itself keeps it.
    // ponytail: a constant, not a profile setting; move it into the profile when a journal needs its own list.
    public static let lookalikes: [String: String] = ["•": "·", "∙": "·", "⋅": "·", "–": "-", "—": "-"]

    public static let `default` = JournalProfile(signifiers: [
        Signifier(symbol: "·", name: "Task", meaning: .task(.open)),
        Signifier(symbol: "x", name: "Done", meaning: .task(.done)),
        Signifier(symbol: ">", name: "Moved", meaning: .task(.moved)),
        Signifier(symbol: "-", name: "Note", meaning: .note),
        Signifier(symbol: "△", name: "Reflection", meaning: .note),
    ])

    public func signifier(for symbol: String) -> Signifier? {
        signifiers.first { $0.symbol == symbol }
    }

    /// The first note signifier, else `-`: what a deleted signifier's lines become.
    public var noteSymbol: String { signifiers.first { $0.meaning == .note }?.symbol ?? "-" }

    /// This profile, still parsing `symbol` as a mark if it was removed or renamed.
    func knowing(_ symbol: String) -> JournalProfile {
        guard symbol != Self.unknownSymbol, signifier(for: symbol) == nil else { return self }
        var p = self
        p.signifiers.append(Signifier(symbol: symbol, name: symbol, meaning: .note))
        return p
    }

    /// Refuses a duplicate symbol, and symbols that are empty, contain whitespace or reuse `¿`,
    /// because the reader format separates the mark from the text with a space.
    public func validate() throws(ProfileError) {
        var seen = Set<String>()
        for s in signifiers {
            if s.symbol.isEmpty || s.symbol == Self.unknownSymbol || s.symbol.contains(where: \.isWhitespace) {
                throw .invalidSymbol(s.symbol)
            }
            if !seen.insert(s.symbol).inserted { throw .duplicateSymbol(s.symbol) }
        }
    }
}
