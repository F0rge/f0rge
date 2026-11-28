import Foundation

public enum LineKind: String, Sendable, Hashable, Codable {
    case heading, entry, continuation
}

/// One word of a transcript line. `unclear` is the reader's `[?]` mark.
public struct Token: Sendable, Hashable, Codable {
    public var text: String
    public var unclear: Bool

    public init(_ text: String, unclear: Bool = false) {
        self.text = text
        self.unclear = unclear
    }
}

/// One handwritten line. An entry carries its signifier (`¿` when unrecognised) and any stacked modifiers.
public struct ParsedLine: Sendable, Hashable, Codable {
    public var kind: LineKind
    public var modifiers: [String]
    public var signifier: String?
    public var tokens: [Token]
    /// Set for headings; may be invalid.
    public var date: JournalDate?

    public init(kind: LineKind, modifiers: [String] = [], signifier: String? = nil, tokens: [Token], date: JournalDate? = nil) {
        self.kind = kind
        self.modifiers = modifiers
        self.signifier = signifier
        self.tokens = tokens
        self.date = date
    }

    /// The words without marks or `[?]`.
    public var text: String { tokens.map(\.text).joined(separator: " ") }

    /// Modifiers then signifier, as written at the line start.
    public var marks: String { (modifiers + [signifier].compactMap { $0 }).joined(separator: " ") }

    /// The line in reader format.
    public var rendered: String {
        let words = tokens.map { $0.unclear ? $0.text + "[?]" : $0.text }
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
    /// `Page N` is the page number. Markdown fences, `<u>` tags and blank lines are dropped.
    // ponytail: blank lines are not kept, so line indices count written lines only.
    public init(parsing text: String, profile: JournalProfile) {
        var raw = text.components(separatedBy: .newlines)
            .map { $0.replacingOccurrences(of: "<u>", with: "").replacingOccurrences(of: "</u>", with: "") }
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !$0.hasPrefix("```") }

        var number: Int?
        if let last = raw.last, let m = last.wholeMatch(of: /[Pp]age\s+(\d+)/) {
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
        while let first = words.first, signifier == nil {
            if first == JournalProfile.unknownSymbol {
                signifier = first
            } else if let s = profile.signifier(for: first) {
                if s.meaning == .modifier { modifiers.append(first) } else { signifier = first }
            } else {
                break
            }
            words.removeFirst()
        }
        let isEntry = signifier != nil || !modifiers.isEmpty
        return ParsedLine(kind: isEntry ? .entry : .continuation, modifiers: modifiers, signifier: signifier, tokens: tokens(words))
    }

    private static func tokens(_ words: [String]) -> [Token] {
        var out: [Token] = []
        for w in words {
            if w == "[?]" {
                if out.isEmpty { out.append(Token("?", unclear: true)) } else { out[out.count - 1].unclear = true }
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

    /// Lines across these transcripts that use `symbol` (or `¿`) as their signifier or a modifier.
    public static func countLines(using symbol: String, in transcripts: [String], profile: JournalProfile) -> Int {
        let known = profile.knowing(symbol)
        return transcripts.reduce(0) { sum, text in
            sum + ParsedPage(parsing: text, profile: known).lines.count { $0.signifier == symbol || $0.modifiers.contains(symbol) }
        }
    }

    /// The last valid date heading, to chain the date rules onto the next page.
    public var lastHeading: JournalDate? {
        lines.last { $0.date?.isValid == true }?.date
    }
}
