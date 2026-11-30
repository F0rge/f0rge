import Foundation

/// A word the main reader got wrong and the real word, from your fixes.
public struct Misread: Sendable, Hashable {
    public var read: String
    public var real: String

    public init(read: String, real: String) {
        self.read = read
        self.real = real
    }
}

/// How cautious the main reader was on recent pages: words it marked `[?]` against words you fixed.
public struct Calibration: Sendable, Hashable {
    public var pages: Int
    public var marked: Int
    public var fixed: Int

    public init(pages: Int, marked: Int, fixed: Int) {
        self.pages = pages
        self.marked = marked
        self.fixed = fixed
    }
}

/// What the main reader is told about this handwriting besides the profile and glossary (`ReaderPrompt.build`).
public struct ReaderContext: Sendable, Hashable {
    public var misreads: [Misread]
    public var names: [String]
    public var calibration: Calibration?

    public init(misreads: [Misread] = [], names: [String] = [], calibration: Calibration? = nil) {
        self.misreads = misreads
        self.names = names
        self.calibration = calibration
    }
}

/// Learning from your fixes, for the reader prompt and Settings. Deterministic and bounded.
public enum Learning {
    /// A fix: you gave a different word than the main reader's (typed, chose the other reading, or fixed an unflagged
    /// word). Inserted words count; "Can't read" (also a word fixed to `[?]` from its word box), accepted and silent
    /// fixes do not.
    public static func isFix(_ c: CorrectionRecord) -> Bool {
        c.resolution.suggestsGlossary && c.final != Token.unreadable && key(c.final) != key(c.mainReading)
    }

    /// The `count` pages with the most fixes among the last `window` reviewed pages (journal order, oldest first);
    /// ties go to the later page. Returned in journal order, for the prompt's worked examples.
    /// With `byFixes` false ("Learn from my fixes" Off), simply the last `count` reviewed pages.
    public static func examplePages(reviewed: [PageID], corrections: [CorrectionRecord], count: Int, window: Int = 10,
                                    byFixes: Bool = true) -> [PageID] {
        guard byFixes else { return Array(reviewed.suffix(max(0, count))) }
        let recent = Array(reviewed.suffix(window))
        let fixes = fixCounts(corrections)
        let picked = recent.enumerated().sorted { (fixes[$0.element, default: 0], $0.offset) > (fixes[$1.element, default: 0], $1.offset) }
            .prefix(max(0, count)).map(\.offset).sorted()
        return picked.map { recent[$0] }
    }

    /// What the main reader is told from your fixes: nothing when `learn` ("Learn from my fixes") is Off; glossary terms
    /// among the names only when `useGlossary` is on.
    public static func context(learn: Bool, useGlossary: Bool, corrections: [CorrectionRecord], documents: [JournalDocument],
                               glossary: [GlossaryEntry], mainReadings: [PageID: ParsedPage]) -> ReaderContext {
        guard learn else { return ReaderContext() }
        return ReaderContext(misreads: misreads(corrections), names: names(in: documents, glossary: useGlossary ? glossary : []),
                             calibration: calibration(mainReadings: mainReadings, corrections: corrections))
    }

    /// Up to `limit` distinct (read → real) word fixes, most recent first. Short phrases only: a side over 3 words or
    /// 40 characters (a line rewritten as a whole) would send journal sentences with every page.
    public static func misreads(_ corrections: [CorrectionRecord], limit: Int = 30) -> [Misread] {
        func short(_ s: String) -> Bool { !key(s).isEmpty && s.count <= 40 && s.split(separator: " ").count <= 3 }
        var seen = Set<String>(), out: [Misread] = []
        for c in corrections.sorted(by: { $0.timestamp > $1.timestamp }) where isFix(c) && short(c.mainReading) && short(c.final) {
            guard out.count < limit, seen.insert("\(key(c.mainReading))\u{0}\(key(c.final))").inserted else { continue }
            out.append(Misread(read: c.mainReading, real: c.final))
        }
        return out
    }

    /// Names and terms from the days within `days` of the latest dated day: capitalised words not at a sentence start
    /// (an entry's first word starts one, as does a word after `.`, `!` or `?`), plus glossary terms (not quirks) those days
    /// mention. Deduplicated ignoring case, most frequent first (then alphabetical), at most `limit`.
    public static func names(in documents: [JournalDocument], glossary: [GlossaryEntry], days: Int = 14, limit: Int = 60) -> [String] {
        let dated = documents.compactMap { doc -> (JournalDocument, Date)? in
            guard case let .day(d) = doc.kind, d.isValid,
                  let date = Calendar(identifier: .gregorian).date(from: DateComponents(year: d.year, month: d.month, day: d.day)) else { return nil }
            return (doc, date)
        }
        guard let latest = dated.map(\.1).max() else { return [] }
        let recent = dated.filter { latest.timeIntervalSince($0.1) < Double(days) * 86_400 }.map(\.0)

        var counts: [String: Int] = [:], forms: [String: String] = [:]
        func add(_ word: String) {
            let k = word.lowercased()
            if forms[k] == nil { forms[k] = word }
            counts[k, default: 0] += 1
        }
        for doc in recent {
            for entry in doc.entries {
                let words = entry.text.split(separator: " ").map(String.init)
                for (i, word) in words.enumerated() where i > 0 {
                    let core = Words.splitCore(word).core
                    guard let first = core.first, first.isUppercase, core != "I",
                          !Words.splitCore(words[i - 1]).suffix.contains(where: { ".!?".contains($0) }) else { continue }
                    add(core)
                }
            }
        }
        let terms = Glossary(glossary)
        for entry in glossary where entry.kind != .quirk && !terms.documents(mentioning: entry, in: recent).isEmpty { add(entry.term) }
        return counts.sorted { ($0.value, $1.key) > ($1.value, $0.key) }.prefix(limit).map { forms[$0.key]! }
    }

    /// Words the main reader marked `[?]` on these pages against the fixes you made on them.
    /// - Parameter mainReadings: the main reader's reading of each page.
    public static func calibration(mainReadings: [PageID: ParsedPage], corrections: [CorrectionRecord]) -> Calibration? {
        guard !mainReadings.isEmpty else { return nil }
        let marked = mainReadings.values.reduce(0) { $0 + $1.lines.reduce(0) { $0 + $1.tokens.count(where: \.unclear) } }
        let fixed = corrections.count { mainReadings[$0.pageID] != nil && isFix($0) }
        return Calibration(pages: mainReadings.count, marked: marked, fixed: fixed)
    }

    /// Settings: words fixed per page over the last `last` reviewed pages, and over the `last` before them (nil when
    /// there are none). `reviewed` is in journal order, oldest first.
    public static func fixesPerPage(reviewed: [PageID], corrections: [CorrectionRecord], last: Int = 10) -> (now: Double, before: Double?)? {
        guard !reviewed.isEmpty, last > 0 else { return nil }
        let fixes = fixCounts(corrections)
        func rate(_ pages: ArraySlice<PageID>) -> Double { Double(pages.reduce(0) { $0 + fixes[$1, default: 0] }) / Double(pages.count) }
        let now = reviewed.suffix(last), before = reviewed.dropLast(last).suffix(last)
        return (rate(now), before.isEmpty ? nil : rate(before))
    }

    /// Where a line's words changed: pairs of ranges in `before` and `after` that differ, in order, from their longest
    /// common subsequence (exact words). An empty `before` range is an insertion, an empty `after` range a deletion.
    public static func changes(from before: [String], to after: [String]) -> [(before: Range<Int>, after: Range<Int>)] {
        var out: [(Range<Int>, Range<Int>)] = [], i = 0, j = 0
        for (a, b) in Words.lcs(before, after) + [(before.count, after.count)] {
            if a > i || b > j { out.append((i..<a, j..<b)) }
            (i, j) = (a + 1, b + 1)
        }
        return out
    }

    /// A line's words as shown in Review, each with the parsed tokens it stands for (`ReviewSession.words`).
    public typealias LineWords = [(text: String, tokens: Range<Int>)]

    /// The corrections a line edit makes: each changed run of words, as `typedUnflagged`, covering the tokens of the
    /// words it replaced (an insertion: the empty range before the next word's tokens), with `box` for those tokens.
    /// Its reading is what the main reader wrote for those tokens (`read`, the parsed line's words), as for a word fix
    /// (`LineMerge.correction`): never a word shown there because you settled or fixed it earlier.
    public static func lineFixes(page: PageID, line: Int, words: LineWords, read: [String], after: String,
                                 box: (Range<Int>) -> NormalizedRect? = { _ in nil }) -> [CorrectionRecord] {
        let new = after.split(whereSeparator: \.isWhitespace).map(String.init)
        return changes(from: words.map(\.text), to: new).map { b, a in
            let covered = words[b].map(\.tokens)
            let at = b.lowerBound < words.count ? words[b.lowerBound].tokens.lowerBound : words.last?.tokens.upperBound ?? 0
            let tokens = covered.isEmpty ? at..<at : covered.map(\.lowerBound).min()!..<covered.map(\.upperBound).max()!
            return CorrectionRecord(pageID: page, line: line, tokens: tokens, mainReading: read[tokens.clamped(to: 0..<read.count)].joined(separator: " "),
                                    final: new[a].joined(separator: " "), resolution: .typedUnflagged, wordBox: box(tokens))
        }
    }

    private static func fixCounts(_ corrections: [CorrectionRecord]) -> [PageID: Int] {
        corrections.reduce(into: [:]) { if isFix($1) { $0[$1.pageID, default: 0] += 1 } }
    }

    private static func key(_ s: String) -> String {
        s.split(separator: " ").map { Words.matchKey(String($0)) }.filter { !$0.isEmpty }.joined(separator: " ")
    }
}
