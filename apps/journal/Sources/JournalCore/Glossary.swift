import Foundation

public enum GlossaryKind: String, Sendable, Hashable, Codable, CaseIterable {
    case person, project, acronym, quirk
}

public enum GlossaryMode: String, Sendable, Hashable, Codable {
    case highlight, fixSilently
}

/// A recurring word with the misreadings it has had. With mode `fixSilently`, every misread is
/// replaced by `term` itself, so `term` must be the exact replacement text.
///
/// Quirks work the same way: a handwriting habit such as "11" read as "77" or "17" is the entry
/// term `11`, misreads `77` and `17`, kind `quirk`; the description belongs in `note`. On a date
/// heading a misread replaces a whole number in the date (`03/77/2026` becomes `03/11/2026`) and the
/// date is read again, so the date rules see the fixed date.
public struct GlossaryEntry: Sendable, Hashable, Codable, Identifiable {
    public var id: UUID
    public var term: String
    public var kind: GlossaryKind
    public var misreads: [String]
    public var mode: GlossaryMode
    public var note: String?

    public init(id: UUID = UUID(), term: String, kind: GlossaryKind, misreads: [String] = [], mode: GlossaryMode = .highlight, note: String? = nil) {
        self.id = id
        self.term = term
        self.kind = kind
        self.misreads = misreads
        self.mode = mode
        self.note = note
    }
}

/// A misreading the glossary replaced; record it as a `glossaryFix` correction.
public struct GlossaryFix: Sendable, Hashable, Codable {
    public var line: Int
    /// Range of the replacement in the fixed page.
    public var tokens: Range<Int>
    public var original: String
    /// The entry's term; on a date heading, the whole fixed heading.
    public var term: String

    public init(line: Int, tokens: Range<Int>, original: String, term: String) {
        self.line = line
        self.tokens = tokens
        self.original = original
        self.term = term
    }
}

/// Proposed from repeated corrections; approve it to create or extend an entry.
public struct GlossarySuggestion: Sendable, Hashable {
    public var term: String
    public var misreads: [String]
    /// Times the most frequent substitution was corrected.
    public var count: Int

    public init(term: String, misreads: [String], count: Int) {
        self.term = term
        self.misreads = misreads
        self.count = count
    }
}

public struct Glossary: Sendable, Hashable {
    public var entries: [GlossaryEntry]

    public init(_ entries: [GlossaryEntry] = []) {
        self.entries = entries
    }

    /// Fixes or flags known misreadings by mode, and flags near-matches of a term.
    public func apply(to page: ParsedPage) -> (page: ParsedPage, fixes: [GlossaryFix], flags: [DoubtFlag]) {
        let terms = Set(entries.map { key($0.term) })
        var out = page
        var fixes: [GlossaryFix] = []
        var flags: [DoubtFlag] = []

        for (li, line) in page.lines.enumerated() {
            if line.kind == .heading {
                if let fixed = fixHeading(line) {
                    out.lines[li] = fixed
                    fixes.append(GlossaryFix(line: li, tokens: 0..<fixed.tokens.count, original: line.text, term: fixed.text))
                }
                continue
            }
            let norm = line.tokens.map { Words.normalized($0.text) }
            var tokens: [Token] = []
            var k = 0
            scan: while k < line.tokens.count {
                for entry in entries {
                    for misread in entry.misreads {
                        let words = misread.split(separator: " ").map { Words.normalized(String($0)) }
                        guard !words.isEmpty, k + words.count <= norm.count, Array(norm[k..<k + words.count]) == words else { continue }
                        let window = Array(line.tokens[k..<k + words.count])
                        let start = tokens.count
                        if entry.mode == .fixSilently {
                            tokens += replace(window, with: entry.term)
                            fixes.append(GlossaryFix(line: li, tokens: start..<tokens.count, original: window.map(\.text).joined(separator: " "), term: entry.term))
                        } else {
                            tokens += window
                            flags.append(DoubtFlag(line: li, tokens: start..<tokens.count, reason: .glossaryMisread(term: entry.term)))
                        }
                        k += words.count
                        continue scan
                    }
                }
                for entry in entries {
                    let n = entry.term.split(separator: " ").count
                    guard k + n <= norm.count else { continue }
                    let candidate = norm[k..<k + n].joined(separator: " ")
                    let target = key(entry.term)
                    guard !terms.contains(candidate), Words.editDistance(candidate, target) <= Self.nearMatchLimit(target.count) else { continue }
                    flags.append(DoubtFlag(line: li, tokens: tokens.count..<tokens.count + n, reason: .glossaryNearMatch(term: entry.term)))
                    tokens += line.tokens[k..<k + n]
                    k += n
                    continue scan
                }
                tokens.append(line.tokens[k])
                k += 1
            }
            out.lines[li].tokens = tokens
        }
        return (out, fixes, flags)
    }

    /// A heading with each whole number that is a silently fixed misread replaced by the entry's term,
    /// its date read again in the format that read the original. Nil when nothing changes.
    private func fixHeading(_ line: ParsedLine) -> ParsedLine? {
        guard let date = line.date, let format = DateFormat.allCases.first(where: { $0.parse(line.text) == date }) else { return nil }
        let swaps = Dictionary(entries.filter { $0.mode == .fixSilently }.flatMap { e in e.misreads.map { ($0, e.term) } },
                               uniquingKeysWith: { first, _ in first })
        var text = "", digits = ""
        for c in line.text + " " {
            if c.isNumber { digits.append(c); continue }
            text += swaps[digits] ?? digits
            digits = ""
            text.append(c)
        }
        text.removeLast()
        guard text != line.text, let fixed = format.parse(text) else { return nil }
        return ParsedLine(kind: .heading, tokens: [Token(text)], date: fixed)
    }

    /// Edits allowed for a near-match of a term with this many characters.
    // ponytail: fixed length bands and no dictionary, so a 5+ letter term can flag a real word one letter away.
    static func nearMatchLimit(_ length: Int) -> Int {
        switch length {
        case ..<5: 0
        case 5..<8: 1
        default: 2
        }
    }

    /// Suggestions from corrections you looked at: the same substitution corrected two or more
    /// times. `acceptAll` and `glossaryFix` never teach. Known terms only get their new misreads.
    public func suggestions(from corrections: [CorrectionRecord]) -> [GlossarySuggestion] {
        var counts: [String: [String: Int]] = [:]  // final key -> misread key -> count
        var terms: [String: String] = [:]          // final key -> first form typed
        var forms: [String: [String]] = [:]        // final key -> misread forms in order

        for c in corrections where c.resolution.teaches {
            let final = key(c.final)
            guard !final.isEmpty else { continue }
            if terms[final] == nil { terms[final] = c.final }
            var seen = Set<String>()
            for reading in [c.mainReading, c.secondReading].compactMap({ $0 }) {
                let r = key(reading)
                guard !r.isEmpty, r != final, seen.insert(r).inserted else { continue }
                counts[final, default: [:]][r, default: 0] += 1
                if !(forms[final] ?? []).contains(where: { key($0) == r }) { forms[final, default: []].append(reading) }
            }
        }

        return counts.compactMap { final, misreads -> GlossarySuggestion? in
            let top = misreads.values.max() ?? 0
            guard top >= 2 else { return nil }
            let known = entries.first { key($0.term) == final }.map { Set($0.misreads.map(key)) }
            let new = (forms[final] ?? []).filter { !(known ?? []).contains(key($0)) }
            if known != nil && new.isEmpty { return nil }
            return GlossarySuggestion(term: terms[final] ?? final, misreads: new, count: top)
        }
        .sorted { ($0.count, $1.term) > ($1.count, $0.term) }
    }

    /// Documents whose text mentions the term, for backlinks between days.
    public func documents(mentioning entry: GlossaryEntry, in documents: [JournalDocument]) -> [JournalDocument] {
        let target = entry.term.split(separator: " ").map { Words.normalized(String($0)) }
        guard !target.isEmpty else { return [] }
        return documents.filter { doc in
            doc.entries.contains { e in
                let words = e.text.split(separator: " ").map { Words.normalized(String($0)) }
                return words.count >= target.count && (0...(words.count - target.count)).contains { Array(words[$0..<$0 + target.count]) == target }
            }
        }
    }

    private func key(_ s: String) -> String {
        s.split(separator: " ").map { Words.normalized(String($0)) }.filter { !$0.isEmpty }.joined(separator: " ")
    }

    /// The term's words in place of the window, keeping punctuation around the window.
    private func replace(_ window: [Token], with term: String) -> [Token] {
        var words = term.split(separator: " ").map { Token(String($0)) }
        guard !words.isEmpty else { return window }
        let head = Words.splitCore(window.first!.text), tail = Words.splitCore(window.last!.text)
        words[0].text = head.prefix + words[0].text
        words[words.count - 1].text += tail.suffix
        return words
    }
}
