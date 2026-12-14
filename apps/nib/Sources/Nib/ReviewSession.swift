import AppKit
import NibCore

/// A highlighted span the user settles in the word box: one core `ReviewItem`.
struct ReviewDoubt: Identifiable, Hashable {
    typealias Kind = ReviewItem.Kind
    /// Position in reading order.
    let id: Int
    let line: Int
    let tokens: Range<Int>
    let reasons: [DoubtReason]
    let kind: Kind
    /// The main reading ("" when the main reader wrote nothing there).
    let main: String
    /// The other reading offered under the field, if any.
    let second: String?
    /// Who offered it: the second reader's name or "Glossary".
    let secondLabel: String?
    /// Why it is highlighted, in a few words ("Readers disagree").
    var reason = ""
    /// The word(s) or line-start mark on the photo, grounded by the model; nil when none would be right (the doubt is
    /// still listed and reviewable). Never a line's box.
    var box: NormalizedRect?

    var restoreKey: LineMerge.DoubtKey {
        let previous = reasons.compactMap { reason -> String? in
            if case let .disagreement(_, other) = reason { return other }
            return nil
        }.last
        return .init(line: line, tokens: tokens, main: main, second: second,
                     previousSecond: kind == .words && tokens.count > 1 ? previous : nil)
    }

    /// A mark the main reader did not know (`¿`; the parser reads any symbol missing from the profile as `¿`).
    /// The word box offers "New Signifier…" beside the other reading, if there is one.
    var offersNewSignifier: Bool { reasons.contains(.unknownSignifier) }
}

/// The core's review items turned into doubts, with their word boxes.
struct ReviewBuild {
    var parsed: ParsedPage
    var fixes: [GlossaryFix]
    var items: [ReviewItem]
    var doubts: [ReviewDoubt]

    init(parsed: ParsedPage, fixes: [GlossaryFix], items: [ReviewItem], secondName: String?, mainName: String? = nil) {
        self.parsed = parsed
        self.fixes = fixes
        self.items = items
        doubts = items.enumerated().map { i, item in
            let fromReader = item.reasons.contains {
                switch $0 {
                case .disagreement, .signifierDisagreement, .missingLine: true
                default: false
                }
            }
            let second = item.alternative
            let label: String? = second == nil ? nil : fromReader ? secondName : "Glossary"
            let main = switch item.kind {
            case .words: Self.spanText(item, in: parsed)
            case .mark: parsed.lines.indices.contains(item.line) ? parsed.lines[item.line].marks : ""
            case .insertWords, .insertLine: ""
            }
            return ReviewDoubt(id: i, line: item.line, tokens: item.tokens, reasons: item.reasons, kind: item.kind, main: main,
                               second: second, secondLabel: label,
                               reason: Self.reason(item, in: parsed, mainName: mainName, secondName: secondName))
        }
    }

    /// The word box's one-line reason: the item's first reason; `[?]` names the reader that wrote it.
    static func reason(_ item: ReviewItem, in page: ParsedPage, mainName: String?, secondName: String?) -> String {
        switch item.reasons.first {
        case .disagreement?, .signifierDisagreement?: return "Readers disagree"
        case .unclear?:
            // A mark's `[?]` is the main reader's; words the main reader lacks are the second's; a word is the main
            // reader's when its own token carries `[?]`, else the second's.
            let tokens = page.lines.indices.contains(item.line) ? page.lines[item.line].tokens : []
            let mainUnsure = switch item.kind {
            case .mark: true
            case .insertWords, .insertLine: false
            case .words: item.tokens.contains { tokens.indices.contains($0) && tokens[$0].unclear }
            }
            return "\((mainUnsure ? mainName : secondName) ?? "Reader") unsure"
        case .unknownSignifier?: return "Unknown mark"
        case .invalidDate?: return "Date not valid"
        case .dateBeforePrevious?: return "Date out of order"
        case .missingLine?: return "Line only \(secondName ?? "one reader") saw"
        case .glossaryMisread?: return "Known misreading"
        case .glossaryNearMatch?: return "Close to a glossary term"
        case nil: return ""
        }
    }

    /// The words an item covers; what its stored word box is keyed by. Empty for marks and insertions.
    static func spanText(_ item: ReviewItem, in page: ParsedPage) -> String {
        guard item.kind == .words, page.lines.indices.contains(item.line) else { return "" }
        let tokens = page.lines[item.line].tokens
        return tokens[item.tokens.clamped(to: 0..<tokens.count)].map(\.text).joined(separator: " ")
    }

    /// Boxes saved by the pipeline (`AppModel.locate`): a word or mark doubt gets its stored grounded box, matched by
    /// line, words and order (`WordBox.matched`; a mark's key is its line with no words). Anything else gets none, and
    /// line anchors are never shown.
    mutating func attach(_ boxes: PageBoxes) { doubts = Self.boxed(doubts, boxes) }

    static func boxed(_ doubts: [ReviewDoubt], _ boxes: PageBoxes) -> [ReviewDoubt] {
        let grounded = doubts.indices.filter { (doubts[$0].kind == .words && !doubts[$0].tokens.isEmpty) || doubts[$0].kind == .mark }
        var out = doubts.map { d -> ReviewDoubt in var d = d; d.box = nil; return d }
        let keys = grounded.map { (line: doubts[$0].line, text: doubts[$0].kind == .mark ? "" : doubts[$0].main) }
        for (i, rect) in zip(grounded, WordBox.matched(keys, in: boxes.words)) { out[i].box = rect }
        return out
    }
}

/// A page's stored boxes from the grounding model: each transcript line's crop anchor (never shown), and a tight box for
/// each doubtful word or line-start mark it found (a mark's `text` is empty: it covers no words). No line anchors means
/// the page was never boxed by the model.
struct PageBoxes: Equatable, Sendable {
    var lines: [Int: NormalizedRect] = [:]
    var words: [WordBox] = []
}

/// The page open in Review: what is settled, edited, selected and being commented.
@Observable @MainActor
final class ReviewSession {
    struct Settled: Equatable { var final: String; var correctionID: UUID }
    enum Piece: Identifiable {
        /// Words standing for `tokens`: a token as read, a settled doubt's final (`settled`) or a word fix.
        case text(String, tokens: Range<Int>, id: String, settled: ReviewDoubt? = nil)
        case doubt(ReviewDoubt)
        var id: String {
            switch self {
            case let .text(_, _, id, _): id
            case let .doubt(d): "d\(d.id)"
            }
        }
    }

    /// A word as shown in an unedited line, with its group's tokens (`LineMerge.Word`) and the open doubt it is part of.
    struct ShownWord {
        var text: String
        /// nil for a word typed into a line edited as a whole.
        var tokens: Range<Int>?
        /// The open doubt it shows.
        var doubt: ReviewDoubt?
        /// The settled doubt whose answer it is part of: fixing it changes that answer.
        var settled: ReviewDoubt?
    }

    var page: PageRecord
    let parsed: ParsedPage
    let fixes: [GlossaryFix]
    private(set) var doubts: [ReviewDoubt]
    let imageURL: URL?
    /// The page photo at full resolution, for the photo pane and the word box's strip; loaded once by `ReviewEditor`.
    var photo: NSImage?
    /// The decode finished (`photo` stays nil when it failed).
    var photoLoaded = false

    var settled: [Int: Settled] = [:]
    var edits: [Int: String] = [:]
    /// Word fixes from word boxes, by line and the tokens they replace (empty: an insertion): token-level, so they sit
    /// beside the line's open doubts (`LineMerge`). Stored as their `typedUnflagged`/`unreadable` corrections.
    var wordFixes: [Int: [Range<Int>: CorrectionRecord]] = [:]
    /// Marks corrected without a reader flag. Separate from words inserted at the start of the line.
    var markFixes: [Int: CorrectionRecord] = [:]
    var selected: Int? { didSet { if selected != nil { markLine = nil } } }
    /// An ordinary or previously settled mark. Highlighted marks use the regular review selection.
    var markLine: Int?
    var draft = ""
    var focusedLine: Int? { didSet { if let focusedLine { lastFocusedLine = focusedLine } } }
    private(set) var lastFocusedLine: Int?
    /// The line being edited inline (double-click a word).
    var editingLine: Int?
    var commentingLine: Int?
    var editingComment: Comment?
    var commentDraft = ""
    /// A word nobody flagged, opened from the transcript (click any word), or a gap to insert one; its word box uses
    /// `draft`. Never open together with `selected`.
    var word: WordTarget? { didSet { if word != nil { markLine = nil } } }
    /// The clicked word's box on the photo, once `AppModel.locateWord` found it.
    var wordRect: NormalizedRect?
    /// `locateWord` is running for `word`.
    var findingWord = false

    struct WordTarget: Equatable {
        var line: Int
        /// Position in `shownWords(line:)`; for an insertion, the word it goes before (count: at the end).
        var index: Int
        /// The parsed tokens the word stands for; nil on an edited line where it was typed.
        var tokens: Range<Int>?
        var text: String
        var insert: Bool
    }

    init(page: PageRecord, review: ReviewBuild, imageURL: URL?) {
        self.page = page
        parsed = review.parsed
        fixes = review.fixes
        doubts = review.doubts

        self.imageURL = imageURL
    }

    /// Boxes located after the page opened.
    func attach(_ boxes: PageBoxes) { doubts = ReviewBuild.boxed(doubts, boxes) }

    var open: [ReviewDoubt] { doubts.filter { isOpen($0) } }
    var canFinishOrSaveNote: Bool { commentingLine != nil || open.isEmpty }
    var selectedDoubt: ReviewDoubt? { selected.flatMap { id in doubts.first { $0.id == id } } }

    var hasWordDraft: Bool {
        guard let original = selectedDoubt?.main ?? word?.text else { return false }
        return draft != original
    }

    func isOpen(_ d: ReviewDoubt) -> Bool {
        // Whole-line edits replace the old words, including any newly flagged by a glossary change.
        if (d.kind == .words || d.kind == .insertWords) && edits[d.line] != nil { return false }
        return settled[d.id] == nil
    }
    func openDoubts(line: Int) -> [ReviewDoubt] { doubts.filter { $0.line == line && isOpen($0) } }
    func position(_ d: ReviewDoubt) -> (Int, Int) { ((open.firstIndex(of: d) ?? 0) + 1, open.count) }

    /// The line's words: tokens with settled doubts, word fixes (`withFixes`) and open doubts over them (`LineMerge`).
    func pieces(line i: Int, withFixes: Bool = true) -> [Piece] {
        guard parsed.lines.indices.contains(i) else { return [] }
        let tokens = parsed.lines[i].tokens
        var spans: [LineSpan] = [], owners: [ReviewDoubt?] = []
        for d in doubts where d.line == i && (d.kind == .insertWords || (d.kind == .words && !d.tokens.isEmpty)) {
            spans.append(LineSpan(tokens: d.tokens, text: settled[d.id]?.final ?? d.main, layer: isOpen(d) ? .open : .settled))
            owners.append(d)
        }
        if withFixes {
            for fix in (wordFixes[i] ?? [:]).values.sorted(by: { $0.timestamp < $1.timestamp }) {
                spans.append(LineSpan(tokens: fix.tokens, text: fix.final, layer: .fix))
                owners.append(nil)
            }
        }
        return LineMerge.parts(tokenCount: tokens.count, spans: spans).map { part in
            switch part {
            case let .token(k): return .text(tokens[k].text, tokens: k..<k + 1, id: "t\(k)")
            case let .span(j):
                if let d = owners[j], spans[j].layer == .open { return .doubt(d) }
                let r = spans[j].tokens
                return .text(spans[j].text, tokens: r, id: "\(owners[j] == nil ? "f" : "s")\(r.lowerBound)-\(r.upperBound)", settled: owners[j])
            }
        }
    }

    func markDoubt(line: Int) -> ReviewDoubt? { doubts.first { $0.line == line && $0.kind == .mark } }

    /// A disagreement can be between an unmarked date heading and a marked entry.
    func hasMarkSlot(line: Int) -> Bool {
        parsed.lines[line].kind != .heading || markDoubt(line: line) != nil
    }

    func canUseMark(_ marks: String, line: Int, profile: JournalProfile) -> Bool {
        (marks.isEmpty && parsed.lines[line].kind == .heading) || profile.canApply(marks: marks, to: lineText(line))
    }

    func openMark(line: Int) {
        selected = nil
        word = nil
        markLine = line
    }

    func insertLines(before line: Int) -> [ReviewDoubt] { doubts.filter { $0.line == line && $0.kind == .insertLine } }

    func marksText(_ i: Int) -> String {
        if let fix = markFixes[i] { return fix.final }
        if let d = markDoubt(line: i), let f = settled[d.id]?.final { return f }
        return parsed.lines.indices.contains(i) ? parsed.lines[i].marks : ""
    }

    /// The line word by word, each with the tokens of its group: settled finals and open doubts' main readings, with
    /// word fixes unless `withFixes` is false (the base a whole-line edit is diffed against).
    func words(line i: Int, withFixes: Bool = true) -> [(text: String, tokens: Range<Int>)] {
        pieces(line: i, withFixes: withFixes).flatMap { piece -> [(text: String, tokens: Range<Int>)] in
            let (text, tokens): (String, Range<Int>) = switch piece {
            case let .text(t, r, _, _): (t, r)
            case let .doubt(d): (d.main, d.tokens)
            }
            return text.split(whereSeparator: \.isWhitespace).map { (String($0), tokens) }
        }
    }

    /// The line as shown, word by word. An unedited line: its words with their groups' tokens, an open doubt's words
    /// carrying the doubt (one entry even when it shows no words). An edited line: its edit, where words kept from before
    /// keep their tokens (so they can still be located) and typed ones have none.
    func shownWords(line i: Int) -> [ShownWord] {
        guard let edit = edits[i] else {
            return pieces(line: i).flatMap { piece -> [ShownWord] in
                switch piece {
                case let .text(t, r, _, settled):
                    return t.split(whereSeparator: \.isWhitespace).map { ShownWord(text: String($0), tokens: r, settled: settled) }
                case let .doubt(d):
                    let w = d.main.split(whereSeparator: \.isWhitespace).map { ShownWord(text: String($0), tokens: d.tokens, doubt: d) }
                    return w.isEmpty ? [ShownWord(text: "", tokens: d.tokens, doubt: d)] : w
                }
            }
        }
        let original = words(line: i, withFixes: false)
        let new = edit.split(whereSeparator: \.isWhitespace).map(String.init)
        var out = new.map { ShownWord(text: $0, tokens: nil) }
        var b = 0, a = 0
        for (before, after) in Learning.changes(from: original.map(\.text), to: new) + [(original.count..<original.count, new.count..<new.count)] {
            // Unchanged words between the changed runs.
            while b < before.lowerBound, a < after.lowerBound { out[a].tokens = original[b].tokens; b += 1; a += 1 }
            (b, a) = (before.upperBound, after.upperBound)
        }
        return out
    }

    /// The words with settled finals, word fixes and open spans' main readings, without line edits.
    func wordsText(_ i: Int, withFixes: Bool = true) -> String {
        pieces(line: i, withFixes: withFixes).map { piece -> String in
            switch piece {
            case let .text(t, _, _, _): t
            case let .doubt(d): d.main
            }
        }.filter { !$0.isEmpty }.joined(separator: " ")
    }

    func lineText(_ i: Int) -> String { edits[i] ?? wordsText(i) }

    /// The reviewed page in reader format, re-parsed so settled marks and dates take effect.
    func transcript(profile: JournalProfile) -> String {
        var out: [String] = []
        for i in 0...parsed.lines.count {
            for d in insertLines(before: i) { if let f = settled[d.id]?.final, !f.isEmpty { out.append(f) } }
            guard i < parsed.lines.count else { break }
            out.append([marksText(i), lineText(i)].filter { !$0.isEmpty }.joined(separator: " "))
        }
        if let n = parsed.pageNumber { out.append("Page \(n)") }
        return ParsedPage(parsing: out.joined(separator: "\n"), profile: profile).text
    }

    var dateRange: String? {
        let dates = parsed.lines.compactMap(\.date).filter(\.isValid)
        guard let first = dates.first, let last = dates.last else { return nil }
        return DayFormat.range(first, last)
    }
}

/// Day titles for lists, toolbars and links.
enum DayFormat {
    static func date(_ d: JournalDate) -> Date? {
        guard d.isValid else { return nil }
        return Calendar.current.date(from: DateComponents(year: d.year, month: d.month, day: d.day))
    }

    static func short(_ d: JournalDate) -> String {
        date(d)?.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated)) ?? "\(d.day)/\(d.month)/\(d.year)"
    }

    static func long(_ d: JournalDate) -> String {
        date(d)?.formatted(.dateTime.weekday(.wide).day().month(.wide)) ?? "\(d.day)/\(d.month)/\(d.year)"
    }

    static func range(_ a: JournalDate, _ b: JournalDate) -> String {
        guard let da = date(a), let db = date(b) else { return short(a) }
        if a == b { return da.formatted(.dateTime.day().month(.abbreviated)) }
        if a.month == b.month { return "\(a.day)–\(db.formatted(.dateTime.day().month(.abbreviated)))" }
        return "\(da.formatted(.dateTime.day().month(.abbreviated)))–\(db.formatted(.dateTime.day().month(.abbreviated)))"
    }

    static func title(_ doc: JournalDocument, long: Bool = false) -> String {
        switch doc.kind {
        case let .day(d): long ? Self.long(d) : short(d)
        case .monthlyReview: "Monthly review"
        case .undated: "Undated"
        }
    }
}
