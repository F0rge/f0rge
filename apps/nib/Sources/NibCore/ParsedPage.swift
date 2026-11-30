import Foundation

public enum LineKind: String, Sendable, Hashable, Codable {
    case heading, entry, continuation
}

/// One word of a transcript line. `unclear` is the reader's `[?]` mark.
public struct Token: Sendable, Hashable, Codable {
    /// A word nobody could read: `[?]` on its own, from a reader or from "Can't read". Parsed as an unclear token.
    public static let unreadable = "[?]"

    public var text: String
    public var unclear: Bool

    public init(_ text: String, unclear: Bool = false) {
        self.text = text
        self.unclear = unclear
    }

    public var isUnreadable: Bool { text == Self.unreadable }
}

/// One handwritten line. An entry carries its signifier (`¿` when unrecognised) and any stacked modifiers
/// (modifier marks, and a sub-item mark written before another signifier).
public struct ParsedLine: Sendable, Hashable, Codable {
    public var kind: LineKind
    public var modifiers: [String]
    public var signifier: String?
    public var tokens: [Token]
    /// Set for headings; may be invalid.
    public var date: JournalDate?
    /// The reader marked the line-start mark `[?]` (`·[?] call`).
    public var markUnclear: Bool

    public init(kind: LineKind, modifiers: [String] = [], signifier: String? = nil, tokens: [Token], date: JournalDate? = nil,
                markUnclear: Bool = false) {
        self.kind = kind
        self.modifiers = modifiers
        self.signifier = signifier
        self.tokens = tokens
        self.date = date
        self.markUnclear = markUnclear
    }

    /// The words without marks or `[?]`.
    public var text: String { tokens.map(\.text).joined(separator: " ") }

    /// Modifiers then signifier, as written at the line start.
    public var marks: String { (modifiers + [signifier].compactMap { $0 }).joined(separator: " ") }

    /// The line in reader format.
    public var rendered: String {
        let words = tokens.map { $0.unclear && !$0.isUnreadable ? $0.text + "[?]" : $0.text }
        let marks = marks.isEmpty ? "" : marks + (markUnclear ? "[?]" : "")
        return ([marks].filter { !$0.isEmpty } + words).joined(separator: " ")
    }
}

/// A page transcript in the reader output format, parsed against a profile.
public struct ParsedPage: Sendable, Hashable, Codable {
    public var lines: [ParsedLine]
    public var pageNumber: Int?

    public init(lines: [ParsedLine], pageNumber: Int? = nil) {
        self.lines = lines
        self.pageNumber = pageNumber
    }

    /// Parses reader output: one line per handwritten line, `<symbol> ` starts an entry,
    /// `¿` is an unknown mark, `word[?]` is unclear, a date-only line is a heading, a final
    /// `Page N` (exactly, capital P) is the page number. Markdown fences, `<u>` tags and blank lines are dropped.
    /// Lookalike marks (`•` for `·`, `—` for `-`) read as the profile's mark, and any other single symbol
    /// (never a letter or digit) starting a line reads as `¿`.
    // ponytail: blank lines are not kept, so line indices count written lines only.
    public init(parsing text: String, profile: JournalProfile) {
        var raw = text.components(separatedBy: .newlines)
            .map { $0.replacingOccurrences(of: "<u>", with: "").replacingOccurrences(of: "</u>", with: "") }
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !$0.hasPrefix("```") }

        var number: Int?
        if let last = raw.last, let m = last.wholeMatch(of: /Page (\d+)/) {
            number = Int(m.1)
            raw.removeLast()
        }
        self.init(lines: raw.map { Self.parseLine($0, profile: profile) }, pageNumber: number)
    }

    private static func parseLine(_ line: String, profile: JournalProfile) -> ParsedLine {
        if let date = profile.dateFormat.parse(line) {
            return ParsedLine(kind: .heading, tokens: [Token(line)], date: date)
        }
        var words = line.split(whereSeparator: \.isWhitespace).map(String.init)
        var modifiers: [String] = []
        var signifier: String?
        var markUnclear = false
        while let first = words.first, signifier == nil {
            let unclear = first.count > 3 && first.hasSuffix("[?]")
            guard let mark = mark(unclear ? String(first.dropLast(3)) : first, profile: profile, lineStart: modifiers.isEmpty) else { break }
            markUnclear = markUnclear || unclear
            switch profile.signifier(for: mark)?.meaning {
            case .modifier?, .subItem?: modifiers.append(mark)
            default: signifier = mark
            }
            words.removeFirst()
        }
        // A sub-item mark stacks like a modifier before another signifier; on its own it is the line's mark.
        if signifier == nil, let last = modifiers.last, profile.signifier(for: last)?.meaning == .subItem {
            signifier = modifiers.removeLast()
        }
        let isEntry = signifier != nil || !modifiers.isEmpty
        return ParsedLine(kind: isEntry ? .entry : .continuation, modifiers: modifiers, signifier: signifier, tokens: tokens(words),
                          markUnclear: markUnclear)
    }

    /// The mark `word` stands for: itself when the profile has it, its lookalike's profile mark, or `¿` for any other
    /// single symbol as the line's first word. Nil for ordinary words.
    private static func mark(_ word: String, profile: JournalProfile, lineStart: Bool) -> String? {
        if word == JournalProfile.unknownSymbol || profile.signifier(for: word) != nil { return word }
        if let alike = JournalProfile.lookalikes[word], profile.signifier(for: alike) != nil { return alike }
        if lineStart, word.count == 1, let c = word.first, !c.isLetter, !c.isNumber { return JournalProfile.unknownSymbol }
        return nil
    }

    private static func tokens(_ words: [String]) -> [Token] {
        var out: [Token] = []
        for w in words {
            if w == Token.unreadable {
                out.append(Token(w, unclear: true)) // its own word: `word[?]` is how a reader marks a word it is unsure of
            } else if w.hasSuffix("[?]") {
                out.append(Token(String(w.dropLast(3)), unclear: true))
            } else {
                out.append(Token(w))
            }
        }
        return out
    }

    /// The page in reader format, the inverse of parsing.
    public var text: String {
        (lines.map(\.rendered) + (pageNumber.map { ["Page \($0)"] } ?? [])).joined(separator: "\n")
    }

    /// Every line whose signifier or a modifier is `old` (a symbol or `¿`) gets `new` there instead.
    /// For "Update N past lines", renaming a symbol, and deleting one (pass `profile.noteSymbol`).
    public func relabelled(from old: String, to new: String) -> ParsedPage {
        var out = self
        for i in out.lines.indices {
            if out.lines[i].signifier == old { out.lines[i].signifier = new }
            out.lines[i].modifiers = out.lines[i].modifiers.map { $0 == old ? new : $0 }
        }
        return out
    }

    /// `relabelled` on reader-format text, e.g. a stored transcript or main reading. `old` need not be in
    /// the profile any more. The result is re-rendered, so blank lines and fences are dropped.
    public static func relabel(_ text: String, from old: String, to new: String, profile: JournalProfile) -> String {
        ParsedPage(parsing: text, profile: profile.knowing(old)).relabelled(from: old, to: new).text
    }

    /// Text with `signifier` deleted from the profile: as a modifier it is removed from each line (`* · Call` becomes
    /// `· Call`); as the line's signifier it becomes `profile.noteSymbol`, as does an entry left with no mark at all.
    /// - Parameter profile: the profile without `signifier`.
    public static func deleting(_ signifier: Signifier, in text: String, profile: JournalProfile) -> String {
        var known = profile
        if known.signifier(for: signifier.symbol) == nil { known.signifiers.append(signifier) }
        var page = ParsedPage(parsing: text, profile: known)
        for i in page.lines.indices where page.lines[i].kind == .entry {
            page.lines[i].modifiers.removeAll { $0 == signifier.symbol }
            if page.lines[i].signifier == signifier.symbol || (page.lines[i].signifier == nil && page.lines[i].modifiers.isEmpty) {
                page.lines[i].signifier = profile.noteSymbol
            }
        }
        return page.text
    }

    /// Lines across these transcripts that use `symbol` (or `¿`) as their signifier or a modifier.
    public static func countLines(using symbol: String, in transcripts: [String], profile: JournalProfile) -> Int {
        let known = profile.knowing(symbol)
        return transcripts.reduce(0) { sum, text in
            sum + ParsedPage(parsing: text, profile: known).lines.count { $0.signifier == symbol || $0.modifiers.contains(symbol) }
        }
    }

    /// Words and line-start marks nobody could read: `[?]` words and `¿` marks.
    public var unreadableCount: Int {
        lines.reduce(0) { n, line in
            n + line.tokens.count(where: \.isUnreadable) + (line.modifiers + [line.signifier].compactMap { $0 }).count { $0 == JournalProfile.unknownSymbol }
        }
    }

    /// The last valid date heading, to chain the date rules onto the next page.
    public var lastHeading: JournalDate? {
        lines.last { $0.date?.isValid == true }?.date
    }
}
