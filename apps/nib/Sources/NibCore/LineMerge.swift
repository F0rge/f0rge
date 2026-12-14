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
    /// What a word box commits: one line, runs of spaces, tabs and newlines (typed or pasted) collapsed to one space,
    /// trimmed. A newline would split the transcript line on Done.
    public static func typed(_ draft: String) -> String {
        draft.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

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

    /// The line's pieces. A span hides lower-layer spans it overlaps; an insertion strictly inside a shown span is
    /// hidden. Insertions at one place all show, a doubt's before a fix's (a word inserted beside an inserted-word
    /// doubt keeps its place whether the doubt is open or settled), then in the order given.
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
                return !s.tokens.isEmpty && !v.tokens.isEmpty && v.tokens.overlaps(s.tokens)
            }
            if !hidden { shown.append(i) }
        }
        let filled = shown.filter { !clamped[$0].tokens.isEmpty }
        let inserts = shown.filter { i in
            clamped[i].tokens.isEmpty && !filled.contains { clamped[$0].tokens.lowerBound < clamped[i].tokens.lowerBound
                && clamped[i].tokens.lowerBound < clamped[$0].tokens.upperBound }
        }.sorted { (clamped[$0].layer == .fix ? 1 : 0, $0) < (clamped[$1].layer == .fix ? 1 : 0, $1) }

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

    /// A doubt as an answer is matched to it: its line, tokens and both readings (an unknown mark, an inserted line and
    /// a line-start insertion can share line and tokens).
    public struct DoubtKey: Equatable, Sendable {
        public var line: Int
        public var tokens: Range<Int>
        public var main: String
        public var second: String?

        /// Older versions offered just the final disagreement inside a merged phrase.
        public var previousSecond: String?

        public init(line: Int, tokens: Range<Int>, main: String, second: String?, previousSecond: String? = nil) {
            self.line = line
            self.tokens = tokens
            self.main = main
            self.second = second
            self.previousSecond = previousSecond
        }
    }

    public struct Restored: Equatable, Sendable {
        /// Whole-line edits by line (an edit back to the original is none).
        public var edits: [Int: String] = [:]
        /// Answers by index into the doubts given.
        public var settled: [Int: CorrectionRecord] = [:]
        /// Corrections to unflagged line-start marks, independent of the line's words.
        public var markFixes: [Int: CorrectionRecord] = [:]
        public var fixes: [CorrectionRecord] = []
    }

    /// What comes back when a page reopens. A reviewed page: nothing, since its transcript already holds every edit,
    /// answer and fix. An unfinished page keeps its latest line edits and the first answer matching each doubt's line,
    /// tokens and readings. Unflagged mark corrections match the original marks. Word fixes (`typedUnflagged`, or
    /// `unreadable` with a `[?]` word on words no doubt has) keep the latest per line and tokens. On a line edited as a whole
    /// the edit wins: its `typedUnflagged` records are the edit's own diff, not fixes.
    /// `unflaggedMarks` gives the original marks by line, including an empty string for a missing mark.
    public static func restore(_ corrections: [CorrectionRecord], edits: [LineEdit], doubts: [DoubtKey], reviewed: Bool,
                               unflaggedMarks: [Int: String] = [:]) -> Restored {
        var out = Restored()
        guard !reviewed else { return out }
        for e in edits { out.edits[e.line] = e.after == e.before ? nil : e.after }
        for c in corrections where c.resolution != .glossaryFix {
            if c.resolution != .typedUnflagged, let i = doubts.indices.first(where: { i in
                let d = doubts[i]
                // Keep a manual answer across phrase expansion, never auto-accept the old partial suggestion.
                let manual = c.resolution == .typed && d.previousSecond != nil && d.previousSecond == c.secondReading
                return d.line == c.line && d.tokens == c.tokens && d.main == c.mainReading
                    && (d.second == c.secondReading || manual) && out.settled[i] == nil
            }) {
                out.settled[i] = c
            } else if c.resolution == .typed, c.tokens == 0..<0, c.secondReading == nil, unflaggedMarks[c.line] == c.mainReading {
                out.markFixes[c.line] = c
            } else if c.resolution == .typedUnflagged || (c.resolution == .unreadable && hasUnreadable(c.final)),
                      out.edits[c.line] == nil {
                out.fixes.removeAll { $0.line == c.line && $0.tokens == c.tokens }
                out.fixes.append(c)
            }
        }
        return out
    }

    /// A settled answer changed from its word box: the same record (so it replaces the old answer, never adds a second)
    /// with the new final and how it now stands against the readings.
    public static func resettled(_ c: CorrectionRecord, final: String, box: NormalizedRect? = nil) -> CorrectionRecord {
        var c = c
        c.final = final
        c.resolution = hasUnreadable(final) ? .unreadable : final == c.mainReading ? .acceptedMain
            : final == c.secondReading ? .choseSecond : .typed
        c.wordBox = box ?? c.wordBox
        c.timestamp = Date()
        return c
    }

    /// Any word of it is `[?]`: Can't Read, which never teaches.
    public static func hasUnreadable(_ text: String) -> Bool { text.split(separator: " ").contains { $0 == Token.unreadable } }

    /// The correction a word fix stores: what the main reader wrote for those tokens, the fixed text and its box. A fix
    /// with a `[?]` word is "Can't read" (`unreadable`, never teaches), even inside a group; anything else is
    /// `typedUnflagged`.
    public static func correction(page: PageID, line: Int, tokens: Range<Int>, read: [String], final: String,
                                  box: NormalizedRect?) -> CorrectionRecord {
        let main = read[tokens.clamped(to: 0..<read.count)].joined(separator: " ")
        return CorrectionRecord(pageID: page, line: line, tokens: tokens, mainReading: main, final: final,
                                resolution: hasUnreadable(final) ? .unreadable : .typedUnflagged, wordBox: box)
    }

    private static func group(of index: Int, in words: [Word]) -> (start: Int, texts: [String]) {
        var a = index, b = index
        while a > 0, words[a - 1].editable, words[a - 1].tokens == words[index].tokens { a -= 1 }
        while b + 1 < words.count, words[b + 1].editable, words[b + 1].tokens == words[index].tokens { b += 1 }
        return (a, words[a...b].map(\.text))
    }

    private static func join(_ texts: [String]) -> String { texts.filter { !$0.isEmpty }.joined(separator: " ") }
}
