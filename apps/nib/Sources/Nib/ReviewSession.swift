import Foundation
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
    /// The word(s) or line-start mark on the photo, grounded by the model; nil when none would be right (the doubt is
    /// still listed and reviewable). Never a line's box.
    var box: NormalizedRect?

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

    init(parsed: ParsedPage, fixes: [GlossaryFix], items: [ReviewItem], secondName: String?) {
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
                               second: second, secondLabel: label)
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
        case text(String, Int)
        case doubt(ReviewDoubt)
        var id: String {
            switch self {
            case let .text(_, k): "t\(k)"
            case let .doubt(d): "d\(d.id)"
            }
        }
    }

    let page: PageRecord
    let parsed: ParsedPage
    let fixes: [GlossaryFix]
    private(set) var doubts: [ReviewDoubt]
    let imageURL: URL?

    var settled: [Int: Settled] = [:]
    var edits: [Int: String] = [:]
    var selected: Int?
    var draft = ""
    var focusedLine: Int? { didSet { if let focusedLine { lastFocusedLine = focusedLine } } }
    private(set) var lastFocusedLine: Int?
    /// The line being edited inline (double-click a word).
    var editingLine: Int?
    var commentingLine: Int?
    var commentDraft = ""
    /// A word nobody flagged, opened from the transcript (click any word), or a gap to insert one; its word box uses
    /// `draft`. Never open together with `selected`.
    var word: WordTarget?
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

    var open: [ReviewDoubt] { doubts.filter { settled[$0.id] == nil } }
    var selectedDoubt: ReviewDoubt? { selected.flatMap { id in doubts.first { $0.id == id } } }

    func isOpen(_ d: ReviewDoubt) -> Bool { settled[d.id] == nil }
    func openDoubts(line: Int) -> [ReviewDoubt] { doubts.filter { $0.line == line && isOpen($0) } }
    func position(_ d: ReviewDoubt) -> (Int, Int) { ((open.firstIndex(of: d) ?? 0) + 1, open.count) }

    /// The line's words: settled spans show their final word, open spans stay as doubts.
    func pieces(line i: Int) -> [Piece] {
        guard parsed.lines.indices.contains(i) else { return [] }
        let tokens = parsed.lines[i].tokens
        let spans = doubts.filter { $0.line == i && ($0.kind == .words || $0.kind == .insertWords) }
        var out: [Piece] = []
        func emit(_ d: ReviewDoubt) {
            if isOpen(d) { out.append(.doubt(d)) } else if let f = settled[d.id]?.final, !f.isEmpty { out.append(.text(f, 1000 + d.id)) }
        }
        var k = 0
        while k <= tokens.count {
            for d in spans where d.kind == .insertWords && d.tokens.lowerBound == k { emit(d) }
            guard k < tokens.count else { break }
            if let d = spans.first(where: { $0.kind == .words && $0.tokens.lowerBound == k && !$0.tokens.isEmpty }) {
                emit(d)
                k = d.tokens.upperBound
            } else {
                out.append(.text(tokens[k].text, k))
                k += 1
            }
        }
        return out
    }

    func markDoubt(line: Int) -> ReviewDoubt? { doubts.first { $0.line == line && $0.kind == .mark } }
    func insertLines(before line: Int) -> [ReviewDoubt] { doubts.filter { $0.line == line && $0.kind == .insertLine } }

    func marksText(_ i: Int) -> String {
        if let d = markDoubt(line: i), let f = settled[d.id]?.final { return f }
        return parsed.lines.indices.contains(i) ? parsed.lines[i].marks : ""
    }

    /// `wordsText` word by word, each with the parsed tokens it stands for: a plain word its own token, a settled or
    /// open doubt's words the doubt's span (empty for an inserted word).
    func words(line i: Int) -> [(text: String, tokens: Range<Int>)] {
        pieces(line: i).flatMap { piece -> [(text: String, tokens: Range<Int>)] in
            let (text, tokens): (String, Range<Int>) = switch piece {
            case let .text(t, k) where k >= 1000: (t, doubts.first { $0.id == k - 1000 }?.tokens ?? 0..<0)
            case let .text(t, k): (t, k..<k + 1)
            case let .doubt(d): (d.main, d.tokens)
            }
            return text.split(whereSeparator: \.isWhitespace).map { (String($0), tokens) }
        }
    }

    /// The line's words as shown: `words(line:)`, or on an edited line its edit, where words kept from before keep their
    /// tokens (so they can still be located) and typed ones have none.
    func shownWords(line i: Int) -> [(text: String, tokens: Range<Int>?)] {
        let original = words(line: i)
        guard let edit = edits[i] else { return original.map { ($0.text, $0.tokens) } }
        let new = edit.split(whereSeparator: \.isWhitespace).map(String.init)
        var out: [(text: String, tokens: Range<Int>?)] = new.map { ($0, nil) }
        var b = 0, a = 0
        for (before, after) in Learning.changes(from: original.map(\.text), to: new) + [(original.count..<original.count, new.count..<new.count)] {
            // Unchanged words between the changed runs.
            while b < before.lowerBound, a < after.lowerBound { out[a].tokens = original[b].tokens; b += 1; a += 1 }
            (b, a) = (before.upperBound, after.upperBound)
        }
        return out
    }

    /// The words with settled finals and open spans' main readings, without line edits.
    func wordsText(_ i: Int) -> String {
        pieces(line: i).map { piece -> String in
            switch piece {
            case let .text(t, _): t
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
