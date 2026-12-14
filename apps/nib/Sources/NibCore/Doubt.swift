import Foundation

/// Why a span of the main reading is highlighted for review.
public enum DoubtReason: Sendable, Hashable, Codable {
    /// The readers wrote different words. `main` is empty when only the second reader saw words here.
    case disagreement(main: String, second: String)
    /// A reader marked the word `[?]`.
    case unclear
    /// The readers read different line-start marks (`""` for none).
    case signifierDisagreement(main: String, second: String)
    /// The main reader wrote `¿`.
    case unknownSignifier
    /// A heading with an impossible month or day. Also a line that looks like a date heading (a date-like token, maybe
    /// with a weekday) but did not parse as one, so it does not start a day: check it or the day merges into the one above.
    case invalidDate
    /// A heading earlier than the previous heading on this page or the previous page.
    case dateBeforePrevious(JournalDate)
    /// The second reader has a line the main reader lacks; it sits before `line`. After the main reading's last line,
    /// `line` is the main page's line count (0 when the main page is empty).
    case missingLine(second: String)
    /// A known misreading of a glossary term (mode `highlight`).
    case glossaryMisread(term: String)
    /// Close to a glossary term but not it.
    case glossaryNearMatch(term: String)
}

/// A highlighted span in the main reading. Line-level reasons (signifiers, missing line, and `unclear` for a
/// `·[?]` mark) use the empty range `0..<0`; a word only the second reader saw uses an empty range at its position.
public struct DoubtFlag: Sendable, Hashable, Codable {
    public var line: Int
    public var tokens: Range<Int>
    public var reason: DoubtReason

    public init(line: Int, tokens: Range<Int>, reason: DoubtReason) {
        self.line = line
        self.tokens = tokens
        self.reason = reason
    }
}

/// One thing to review: every flag on the same span merged, with all their reasons.
public struct ReviewItem: Sendable, Hashable {
    public enum Kind: Sendable, Hashable {
        /// Words in the main reading.
        case words
        /// Words only the second reader saw, inserted at `tokens.lowerBound`.
        case insertWords
        /// The line-start marks.
        case mark
        /// A line only the second reader has, before `line`.
        case insertLine
    }

    public var line: Int
    public var tokens: Range<Int>
    public var kind: Kind
    public var reasons: [DoubtReason]
    /// The other reading to offer: the second reader's words, mark or line, else a glossary term.
    public var alternative: String?

    public init(line: Int, tokens: Range<Int>, kind: Kind, reasons: [DoubtReason], alternative: String? = nil) {
        self.line = line
        self.tokens = tokens
        self.kind = kind
        self.reasons = reasons
        self.alternative = alternative
    }
}

extension DoubtFlag {
    /// One item per span, for display. Word flags merge when their spans overlap (the item covers both),
    /// insertions when they sit at the same position, mark flags per line. Missing lines never merge.
    /// A reader's alternative wins over a glossary term. Supply the main page to fill in shared words
    /// when a flag covers only part of the highlight.
    public static func merged(_ flags: [DoubtFlag], in page: ParsedPage? = nil) -> [ReviewItem] {
        var groups: [(line: Int, tokens: Range<Int>, kind: ReviewItem.Kind, flags: [DoubtFlag])] = []
        for flag in flags.sorted(by: Doubt.order) {
            let kind = flag.kind
            let match = kind == .insertLine ? nil : groups.lastIndex { item in
                guard item.line == flag.line else { return false }
                // LineMerge hides an insertion strictly inside a phrase. Include it in that phrase's
                // alternative, leaving insertions at either edge independently reviewable.
                if kind == .insertWords, item.kind == .words {
                    return item.tokens.lowerBound < flag.tokens.lowerBound && flag.tokens.lowerBound < item.tokens.upperBound
                }
                guard item.kind == kind else { return false }
                switch kind {
                case .words: return item.tokens.overlaps(flag.tokens) || item.tokens == flag.tokens
                case .insertWords: return item.tokens.lowerBound == flag.tokens.lowerBound
                case .mark, .insertLine: return true
                }
            }
            guard let i = match else {
                groups.append((flag.line, flag.tokens, kind, [flag]))
                continue
            }
            let span = groups[i].tokens
            groups[i].tokens = span.lowerBound..<max(span.upperBound, flag.tokens.upperBound)
            groups[i].flags.append(flag)
        }
        return groups.map { group in
            ReviewItem(line: group.line, tokens: group.tokens, kind: group.kind, reasons: group.flags.map(\.reason),
                       alternative: replacement(for: group.flags, covering: group.tokens, in: page))
        }
    }

    /// Choosing the other reading replaces the whole highlight. Apply its changes to that slice of the
    /// main text so every agreed word stays in place. Without the text, never offer a partial replacement.
    private static func replacement(for flags: [DoubtFlag], covering span: Range<Int>, in page: ParsedPage?) -> String? {
        let reader = flags.filter { $0.alternative.fromReader }
        let changes = reader.isEmpty ? flags.filter { $0.alternative.text != nil } : reader
        guard let first = changes.first else { return nil }
        if first.tokens == span { return first.alternative.text }
        guard let page, page.lines.indices.contains(first.line) else { return nil }
        let tokens = page.lines[first.line].tokens
        guard span.clamped(to: tokens.indices) == span else { return nil }
        let edits = changes.map { change in
            let start = change.tokens.lowerBound - span.lowerBound
            return LineSpan(tokens: start..<start + change.tokens.count, text: change.alternative.text ?? "", layer: .settled)
        }
        return LineMerge.text(tokens: tokens[span].map(\.text), spans: edits)
    }

    var kind: ReviewItem.Kind {
        switch reason {
        case .signifierDisagreement, .unknownSignifier: .mark
        case .missingLine: .insertLine
        case .disagreement: tokens.isEmpty ? .insertWords : .words
        case .unclear: tokens.isEmpty ? .mark : .words
        case .invalidDate, .dateBeforePrevious, .glossaryMisread, .glossaryNearMatch: .words
        }
    }

    private var alternative: (text: String?, fromReader: Bool) {
        switch reason {
        case let .disagreement(_, second), let .signifierDisagreement(_, second), let .missingLine(second): (second, true)
        case let .glossaryMisread(term), let .glossaryNearMatch(term): (term, false)
        case .unclear, .unknownSignifier, .invalidDate, .dateBeforePrevious: (nil, false)
        }
    }
}

/// The main reading after glossary fixes, with everything to review.
public struct PageReview: Sendable, Hashable {
    public var page: ParsedPage
    public var fixes: [GlossaryFix]
    public var flags: [DoubtFlag]

    /// `flags` merged to one item per span, for display.
    public var items: [ReviewItem] { DoubtFlag.merged(flags, in: page) }
}

public enum Doubt {
    /// The full pipeline for a freshly read page: glossary fixes on both readings, then all flags.
    public static func review(main: ParsedPage, second: ParsedPage?, glossary: Glossary, previousHeading: JournalDate? = nil) -> PageReview {
        let fixedMain = glossary.apply(to: main, previousHeading: previousHeading)
        let fixedSecond = second.map { glossary.apply(to: $0, previousHeading: previousHeading).page }
        let flags = Self.flags(main: fixedMain.page, second: fixedSecond, previousHeading: previousHeading) + fixedMain.flags
        return PageReview(page: fixedMain.page, fixes: fixedMain.fixes, flags: flags.sorted(by: order))
    }

    /// Reader disagreement, `[?]`, signifier and date flags. Without a second reading only
    /// `[?]`, `¿` and date rules apply.
    public static func flags(main: ParsedPage, second: ParsedPage?, previousHeading: JournalDate? = nil) -> [DoubtFlag] {
        var flags: [DoubtFlag] = []
        let a = main.lines

        if let b = second?.lines {
            let alignment = alignLines(a, b)
            for (k, (i, j)) in alignment.enumerated() {
                switch (i, j) {
                case let (i?, j?):
                    flags += compare(a[i], b[j], line: i)
                case let (i?, nil):
                    if !a[i].tokens.isEmpty {
                        flags.append(DoubtFlag(line: i, tokens: 0..<a[i].tokens.count, reason: .disagreement(main: a[i].text, second: "")))
                    }
                    flags += unclear(a[i], line: i, secondUnclear: [])
                case let (nil, j?):
                    let next = alignment[k...].first { $0.0 != nil }?.0 ?? a.count
                    flags.append(DoubtFlag(line: next, tokens: 0..<0, reason: .missingLine(second: b[j].rendered)))
                case (nil, nil):
                    break
                }
            }
        } else {
            for (i, line) in a.enumerated() { flags += unclear(line, line: i, secondUnclear: []) }
        }

        for (i, line) in a.enumerated() where line.signifier == JournalProfile.unknownSymbol {
            flags.append(DoubtFlag(line: i, tokens: 0..<0, reason: .unknownSignifier))
        }
        for (i, line) in a.enumerated() where line.markUnclear {
            flags.append(DoubtFlag(line: i, tokens: 0..<0, reason: .unclear))
        }
        for (i, line) in a.enumerated() where line.kind != .heading && looksLikeHeading(line) {
            flags.append(DoubtFlag(line: i, tokens: 0..<line.tokens.count, reason: .invalidDate))
        }

        var previous = previousHeading
        for (i, line) in a.enumerated() {
            guard let date = line.date else { continue }
            if !date.isValid {
                flags.append(DoubtFlag(line: i, tokens: 0..<line.tokens.count, reason: .invalidDate))
                continue
            }
            if let p = previous, date < p {
                flags.append(DoubtFlag(line: i, tokens: 0..<line.tokens.count, reason: .dateBeforePrevious(p)))
            }
            previous = date
        }
        return flags.sorted(by: order)
    }

    /// A date-like token (digits separated by `/`, `.` or `-`, three groups), alone or with a weekday word.
    // ponytail: English weekday names only; add others when a journal uses them.
    static func looksLikeHeading(_ line: ParsedLine) -> Bool {
        let words = line.tokens.map { Words.splitCore($0.text).core.lowercased() }
        guard (1...2).contains(words.count),
              words.contains(where: { $0.wholeMatch(of: /\d{1,4}[\/.\-]\d{1,2}[\/.\-]\d{1,4}/) != nil }) else { return false }
        return words.count == 1 || words.contains(where: weekdays.contains)
    }

    static let weekdays: Set = ["mon", "monday", "tue", "tues", "tuesday", "wed", "wednesday", "thu", "thur", "thurs", "thursday",
                                "fri", "friday", "sat", "saturday", "sun", "sunday"]

    static func order(_ l: DoubtFlag, _ r: DoubtFlag) -> Bool {
        (l.line, l.tokens.lowerBound, l.tokens.upperBound) < (r.line, r.tokens.lowerBound, r.tokens.upperBound)
    }

    /// Aligns lines by word similarity, tolerating extra or missing lines on either side.
    static func alignLines(_ a: [ParsedLine], _ b: [ParsedLine]) -> [(Int?, Int?)] {
        let n = a.count, m = b.count
        // Small bonus so lines at matching positions pair even when no word agrees.
        let sim = a.map { x in b.map { y in Words.similarity(x.tokens.map(\.text), y.tokens.map(\.text)) + 0.01 } }
        var score = Array(repeating: Array(repeating: 0.0, count: m + 1), count: n + 1)
        for i in stride(from: n - 1, through: 0, by: -1) {
            for j in stride(from: m - 1, through: 0, by: -1) {
                score[i][j] = max(score[i + 1][j + 1] + sim[i][j], score[i + 1][j], score[i][j + 1])
            }
        }
        var out: [(Int?, Int?)] = []
        var i = 0, j = 0
        while i < n || j < m {
            if i < n, j < m, score[i][j] == score[i + 1][j + 1] + sim[i][j] { out.append((i, j)); i += 1; j += 1 }
            else if i < n, j == m || score[i][j] == score[i + 1][j] { out.append((i, nil)); i += 1 }
            else { out.append((nil, j)); j += 1 }
        }
        return out
    }

    private static func compare(_ x: ParsedLine, _ y: ParsedLine, line: Int) -> [DoubtFlag] {
        var flags: [DoubtFlag] = []
        if x.marks != y.marks {
            flags.append(DoubtFlag(line: line, tokens: 0..<0, reason: .signifierDisagreement(main: x.marks, second: y.marks)))
        }
        let pairs = Words.lcs(x.tokens.map { Words.normalized($0.text) }, y.tokens.map { Words.normalized($0.text) })
        var i = 0, j = 0
        for (pi, pj) in pairs + [(x.tokens.count, y.tokens.count)] {
            if i < pi || j < pj {
                flags.append(DoubtFlag(line: line, tokens: i..<pi, reason: .disagreement(
                    main: x.tokens[i..<pi].map(\.text).joined(separator: " "),
                    second: y.tokens[j..<pj].map(\.text).joined(separator: " "))))
            }
            (i, j) = (pi + 1, pj + 1)
        }
        let secondUnclear = Set(pairs.filter { y.tokens[$0.1].unclear }.map(\.0))
        return flags + unclear(x, line: line, secondUnclear: secondUnclear)
    }

    private static func unclear(_ x: ParsedLine, line: Int, secondUnclear: Set<Int>) -> [DoubtFlag] {
        x.tokens.indices.filter { x.tokens[$0].unclear || secondUnclear.contains($0) }
            .map { DoubtFlag(line: line, tokens: $0..<$0 + 1, reason: .unclear) }
    }
}
