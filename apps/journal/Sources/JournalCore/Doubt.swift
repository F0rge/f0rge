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
    /// A heading with an impossible month or day.
    case invalidDate
    /// A heading earlier than the previous heading on this page or the previous page.
    case dateBeforePrevious(JournalDate)
    /// The second reader has a line the main reader lacks; it sits before `line`.
    case missingLine(second: String)
    /// A known misreading of a glossary term (mode `highlight`).
    case glossaryMisread(term: String)
    /// Close to a glossary term but not it.
    case glossaryNearMatch(term: String)
}

/// A highlighted span in the main reading. Line-level reasons (signifiers, missing line)
/// use the empty range `0..<0`; a word only the second reader saw uses an empty range at its position.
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

/// The main reading after glossary fixes, with everything to review.
public struct PageReview: Sendable, Hashable {
    public var page: ParsedPage
    public var fixes: [GlossaryFix]
    public var flags: [DoubtFlag]
}

public enum Doubt {
    /// The full pipeline for a freshly read page: glossary fixes on both readings, then all flags.
    public static func review(main: ParsedPage, second: ParsedPage?, glossary: Glossary, previousHeading: JournalDate? = nil) -> PageReview {
        let fixedMain = glossary.apply(to: main)
        let fixedSecond = second.map { glossary.apply(to: $0).page }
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

    private static func order(_ l: DoubtFlag, _ r: DoubtFlag) -> Bool {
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
