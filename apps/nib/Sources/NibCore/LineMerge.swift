import Foundation

/// A run of a transcript line's parsed tokens shown as other words in review: a doubt (settled, or still open with its
/// main reading) or a word fix you made from a word box. An empty `tokens` range inserts `text` before token
/// `tokens.lowerBound`.
public struct LineSpan: Equatable, Sendable {
    /// Which wins where spans overlap: an open doubt (it still needs you), then your word fix, then a settled doubt.
    public enum Layer: Int, Comparable, Sendable {
        case settled, fix, open
        public static func < (a: Layer, b: Layer) -> Bool { a.rawValue < b.rawValue }
    }

    public var tokens: Range<Int>
    public var text: String
    public var layer: Layer

    public init(tokens: Range<Int>, text: String, layer: Layer) {
        self.tokens = tokens
        self.text = text
        self.layer = layer
    }
}

/// One line in review: its parsed tokens with settled doubts, word fixes and open doubts layered over them. Word fixes
/// are token-level, so they live beside a line's open doubts; a whole-line edit replaces all of it.
public enum LineMerge {
    /// A piece of the line in reading order: a token left as read, or a span (index into the spans given).
    public enum Part: Equatable, Sendable {
        case token(Int)
        case span(Int)
    }

    /// A word as shown, with the tokens of the group it belongs to (every word of a span shares the span's tokens).
    /// `editable` is false for an open doubt's words: the doubt's own word box settles them.
    public struct Word: Equatable, Sendable {
        public var text: String
        public var tokens: Range<Int>
        public var editable: Bool

        public init(_ text: String, tokens: Range<Int>, editable: Bool = true) {
            self.text = text
            self.tokens = tokens
            self.editable = editable
        }
    }

    /// The line's pieces. A span hides lower-layer spans it overlaps (and, when not an open doubt, a lower-layer
    /// insertion at the same place: a fix there was made from that insertion's words); an insertion strictly inside a
    /// shown span is hidden. Insertions at one place go in layer order, then in the order given.
    public static func parts(tokenCount: Int, spans: [LineSpan]) -> [Part] {
        let clamped = spans.map { s -> LineSpan in
            var s = s
            let lo = min(max(s.tokens.lowerBound, 0), tokenCount)
            s.tokens = lo..<min(max(s.tokens.upperBound, lo), tokenCount)
            return s
        }
        var shown: [Int] = []
        for i in clamped.indices.sorted(by: { (clamped[$0].layer, $0) > (clamped[$1].layer, $1) }) {
            let s = clamped[i]
            let hidden = shown.contains { j in
                let v = clamped[j]
                if s.tokens.isEmpty, v.tokens.isEmpty {
                    return v.tokens.lowerBound == s.tokens.lowerBound && v.layer > s.layer && v.layer != .open
                }
                return !s.tokens.isEmpty && !v.tokens.isEmpty && v.tokens.overlaps(s.tokens)
            }
            if !hidden { shown.append(i) }
        }
        let filled = shown.filter { !clamped[$0].tokens.isEmpty }
        let inserts = shown.filter { i in
            clamped[i].tokens.isEmpty && !filled.contains { clamped[$0].tokens.lowerBound < clamped[i].tokens.lowerBound
                && clamped[i].tokens.lowerBound < clamped[$0].tokens.upperBound }
        }.sorted { (clamped[$0].layer, $0) < (clamped[$1].layer, $1) }

        var out: [Part] = [], k = 0
        while k <= tokenCount {
            out += inserts.filter { clamped[$0].tokens.lowerBound == k }.map { .span($0) }
            guard k < tokenCount else { break }
            if let j = filled.first(where: { clamped[$0].tokens.lowerBound == k }) {
                out.append(.span(j))
                k = clamped[j].tokens.upperBound
            } else {
                out.append(.token(k))
                k += 1
            }
        }
        return out
    }

    /// The line's text: tokens, then spans over them, as `parts` lays them out.
    public static func text(tokens: [String], spans: [LineSpan]) -> String {
        parts(tokenCount: tokens.count, spans: spans).map { part in
            switch part {
            case let .token(k): tokens[k]
            case let .span(j): spans[j].text
            }
        }.filter { !$0.isEmpty }.joined(separator: " ")
    }

    /// The word fix that puts `text` in place of shown word `index`: the tokens of its group and the group's new text
    /// (its other words kept). nil when nothing changes or the word is an open doubt's.
    public static func replacing(_ index: Int, with text: String, in words: [Word]) -> (tokens: Range<Int>, text: String)? {
        guard words.indices.contains(index), words[index].editable, words[index].text != text else { return nil }
        var group = self.group(of: index, in: words)
        group.texts[index - group.start] = text
        return (words[index].tokens, join(group.texts))
    }

    /// The word fix that inserts `text` before shown word `index` (`words.count`: after the last): inside a group of
    /// several words, that group with `text` added; next to an inserted group, that group extended; otherwise a new
    /// insertion at the token boundary.
    public static func inserting(_ text: String, before index: Int, in words: [Word]) -> (tokens: Range<Int>, text: String)? {
        guard !text.isEmpty, (0...words.count).contains(index) else { return nil }
        let prev = index > 0 ? words[index - 1] : nil, next = index < words.count ? words[index] : nil
        if let prev, let next, prev.editable, next.editable, prev.tokens == next.tokens {
            var group = self.group(of: index, in: words)
            group.texts.insert(text, at: index - group.start)
            return (next.tokens, join(group.texts))
        }
        if let prev, prev.editable, prev.tokens.isEmpty {
            return (prev.tokens, join(self.group(of: index - 1, in: words).texts + [text]))
        }
        if let next, next.editable, next.tokens.isEmpty {
            return (next.tokens, join([text] + self.group(of: index, in: words).texts))
        }
        let k = next?.tokens.lowerBound ?? prev?.tokens.upperBound ?? 0
        return (k..<k, text)
    }

    /// Which stored corrections come back when an unfinished page reopens. A correction on a doubt's line and tokens
    /// settles that doubt (the first one per doubt); a later one on a settled doubt's words, and any word fix
    /// (`typedUnflagged`, or `unreadable` on words nobody flagged), is a word fix again (the latest per line and tokens).
    /// On a line edited as a whole the edit wins: its `typedUnflagged` records are the edit's own diff, not fixes.
    public static func restore(_ corrections: [CorrectionRecord], doubts: [(line: Int, tokens: Range<Int>)],
                               editedLines: Set<Int>) -> (settled: [Int: CorrectionRecord], fixes: [CorrectionRecord]) {
        var settled: [Int: CorrectionRecord] = [:], fixes: [CorrectionRecord] = []
        for c in corrections where c.resolution != .glossaryFix {
            if c.resolution != .typedUnflagged,
               let i = doubts.indices.first(where: { doubts[$0].line == c.line && doubts[$0].tokens == c.tokens && settled[$0] == nil }) {
                settled[i] = c
            } else if c.resolution == .typedUnflagged || c.resolution == .unreadable, !editedLines.contains(c.line) {
                fixes.removeAll { $0.line == c.line && $0.tokens == c.tokens }
                fixes.append(c)
            }
        }
        return (settled, fixes)
    }

    /// The correction a word fix stores: what the main reader wrote for those tokens, the fixed text and its box. A
    /// word fixed to `[?]` is "Can't read" (`unreadable`, never teaches); anything else is `typedUnflagged`.
    public static func correction(page: PageID, line: Int, tokens: Range<Int>, read: [String], final: String,
                                  box: NormalizedRect?) -> CorrectionRecord {
        let main = read[tokens.clamped(to: 0..<read.count)].joined(separator: " ")
        return CorrectionRecord(pageID: page, line: line, tokens: tokens, mainReading: main, final: final,
                                resolution: final == Token.unreadable ? .unreadable : .typedUnflagged, wordBox: box)
    }

    private static func group(of index: Int, in words: [Word]) -> (start: Int, texts: [String]) {
        var a = index, b = index
        while a > 0, words[a - 1].editable, words[a - 1].tokens == words[index].tokens { a -= 1 }
        while b + 1 < words.count, words[b + 1].editable, words[b + 1].tokens == words[index].tokens { b += 1 }
        return (a, words[a...b].map(\.text))
    }

    private static func join(_ texts: [String]) -> String { texts.filter { !$0.isEmpty }.joined(separator: " ") }
}
