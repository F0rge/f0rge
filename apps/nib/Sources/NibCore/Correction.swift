import Foundation

public typealias PageID = UUID

/// A rectangle in 0...1 page coordinates, origin top-left.
public struct NormalizedRect: Sendable, Hashable, Codable {
    public var x: Double
    public var y: Double
    public var width: Double
    public var height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }
}

/// How a doubtful word was settled. Stored as its raw value in a TEXT column (no CHECK), so a new case needs no migration;
/// an older build cannot read a library holding one.
public enum Resolution: String, Sendable, Hashable, Codable, CaseIterable {
    case acceptedMain, choseSecond, typed, acceptAll, glossaryFix
    /// A word nobody flagged, fixed by hand (its word box, or an inline line edit). An empty `tokens` range with an
    /// empty main reading is an inserted word.
    case typedUnflagged
    /// "Can't read" (⌘.): the word became `[?]` (`Token.unreadable`), a mark the unknown symbol. Never teaches.
    case unreadable

    /// Only words you looked at teach: they count for the worked example pages.
    public var teaches: Bool {
        switch self {
        case .acceptedMain, .choseSecond, .typed, .typedUnflagged: true
        case .acceptAll, .glossaryFix, .unreadable: false
        }
    }

    /// The main reader was wrong and you gave the real word: these propose glossary entries, list misreads for the
    /// reader and count as fixes.
    public var suggestsGlossary: Bool { self == .typed || self == .choseSecond || self == .typedUnflagged }
}

/// One settled doubtful word (or word span) on a page.
public struct CorrectionRecord: Sendable, Hashable, Codable, Identifiable {
    public var id: UUID
    public var pageID: PageID
    public var line: Int
    public var tokens: Range<Int>
    public var mainReading: String
    public var secondReading: String?
    public var final: String
    public var resolution: Resolution
    public var wordBox: NormalizedRect?
    public var timestamp: Date

    public init(id: UUID = UUID(), pageID: PageID, line: Int, tokens: Range<Int>, mainReading: String, secondReading: String? = nil,
                final: String, resolution: Resolution, wordBox: NormalizedRect? = nil, timestamp: Date = Date()) {
        self.id = id
        self.pageID = pageID
        self.line = line
        self.tokens = tokens
        self.mainReading = mainReading
        self.secondReading = secondReading
        self.final = final
        self.resolution = resolution
        self.wordBox = wordBox
        self.timestamp = timestamp
    }
}

/// An edit to a plain line, kept as its before and after text.
public struct LineEdit: Sendable, Hashable, Codable, Identifiable {
    public var id: UUID
    public var pageID: PageID
    public var line: Int
    public var before: String
    public var after: String
    public var timestamp: Date

    public init(id: UUID = UUID(), pageID: PageID, line: Int, before: String, after: String, timestamp: Date = Date()) {
        self.id = id
        self.pageID = pageID
        self.line = line
        self.before = before
        self.after = after
        self.timestamp = timestamp
    }
}
