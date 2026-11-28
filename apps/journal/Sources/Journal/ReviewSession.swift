import Foundation
import JournalCore

/// A highlighted span the user settles in the word box.
struct ReviewDoubt: Identifiable, Hashable {
    enum Kind { case words, mark, insertWords, insertLine }
    /// Position in reading order.
    let id: Int
    let line: Int
    let tokens: Range<Int>
    let reason: DoubtReason
    let kind: Kind
    /// The main reading ("" when the main reader wrote nothing there).
    let main: String
    /// The other reading offered under the field, if any.
    let second: String?
    /// Who offered it: the second reader's name or "Glossary".
    let secondLabel: String?
    var box: NormalizedRect?
}

/// Core flags turned into reviewable doubts, one per span.
struct ReviewBuild {
    var parsed: ParsedPage
    var fixes: [GlossaryFix]
    var doubts: [ReviewDoubt] = []

    init(parsed: ParsedPage, fixes: [GlossaryFix], flags: [DoubtFlag], secondName: String?) {
        self.parsed = parsed
        self.fixes = fixes
        var kept: [ReviewDoubt] = []
        for flag in flags {
            let d = Self.doubt(flag, id: 0, parsed: parsed, secondName: secondName)
            // ponytail: overlapping flags on one span collapse to one; the one offering another reading wins.
            if let i = kept.firstIndex(where: { Self.overlaps($0, d) }) {
                if kept[i].second == nil, d.second != nil { kept[i] = d }
                continue
            }
            kept.append(d)
        }
        doubts = kept.enumerated().map { i, d in
            ReviewDoubt(id: i, line: d.line, tokens: d.tokens, reason: d.reason, kind: d.kind, main: d.main, second: d.second, secondLabel: d.secondLabel)
        }
    }

    private static func doubt(_ flag: DoubtFlag, id: Int, parsed: ParsedPage, secondName: String?) -> ReviewDoubt {
        let line = parsed.lines.indices.contains(flag.line) ? parsed.lines[flag.line] : nil
        let words = line.map { $0.tokens[flag.tokens.clamped(to: 0..<$0.tokens.count)].map(\.text).joined(separator: " ") } ?? ""
        let kind: ReviewDoubt.Kind
        var main = words
        var second: String?
        var label = secondName
        switch flag.reason {
        case let .disagreement(_, s):
            kind = flag.tokens.isEmpty ? .insertWords : .words
            second = s
        case let .signifierDisagreement(m, s):
            kind = .mark
            main = m
            second = s
        case .unknownSignifier:
            kind = .mark
            main = JournalProfile.unknownSymbol
            second = "New Signifier…"
            label = nil
        case let .missingLine(s):
            kind = .insertLine
            main = ""
            second = s
        case let .glossaryMisread(term), let .glossaryNearMatch(term):
            kind = .words
            second = term
            label = "Glossary"
        case .unclear, .invalidDate, .dateBeforePrevious:
            kind = .words
        }
        return ReviewDoubt(id: id, line: flag.line, tokens: flag.tokens, reason: flag.reason, kind: kind, main: main,
                           second: second, secondLabel: second == nil ? nil : label)
    }

    private static func overlaps(_ a: ReviewDoubt, _ b: ReviewDoubt) -> Bool {
        guard a.line == b.line, a.kind == b.kind else { return false }
        switch a.kind {
        case .mark, .insertLine: return true
        case .words: return a.tokens.overlaps(b.tokens)
        case .insertWords: return a.tokens.lowerBound == b.tokens.lowerBound
        }
    }

    /// Word boxes for each doubt: the detected words at its token positions, else the line band.
    // ponytail: assumes detected line i is transcript line i; real alignment (reading order + fuzzy text)
    // and the main-reader position request belong in JournalCore.
    mutating func attachBoxes(_ boxes: [WordBox]) {
        let count = max(parsed.lines.count, 1)
        for i in doubts.indices {
            let d = doubts[i]
            let lineBoxes = boxes.filter { $0.line == d.line }.map(\.rect)
            let line = parsed.lines.indices.contains(d.line) ? parsed.lines[d.line] : nil
            let marks = (line?.modifiers.count ?? 0) + (line?.signifier == nil ? 0 : 1)
            let band = union(lineBoxes) ?? NormalizedRect(x: 0.06, y: 0.08 + 0.84 * Double(d.line) / Double(count), width: 0.88, height: 0.84 / Double(count))
            let picked: [NormalizedRect] = switch d.kind {
            case .words: Array(lineBoxes.dropFirst(marks + d.tokens.lowerBound).prefix(d.tokens.count))
            case .mark: Array(lineBoxes.prefix(marks))
            case .insertWords: Array(lineBoxes.dropFirst(marks + d.tokens.lowerBound).prefix(1))
            case .insertLine: []
            }
            doubts[i].box = union(picked) ?? band
        }
    }

    private func union(_ rects: [NormalizedRect]) -> NormalizedRect? {
        guard let first = rects.first else { return nil }
        var minX = first.x, minY = first.y, maxX = first.x + first.width, maxY = first.y + first.height
        for r in rects.dropFirst() {
            minX = min(minX, r.x); minY = min(minY, r.y)
            maxX = max(maxX, r.x + r.width); maxY = max(maxY, r.y + r.height)
        }
        return NormalizedRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
    }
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
    let doubts: [ReviewDoubt]
    let secondName: String?
    let imageURL: URL?

    var settled: [Int: Settled] = [:]
    var edits: [Int: String] = [:]
    var selected: Int?
    var draft = ""
    var focusedLine: Int? { didSet { if let focusedLine { lastFocusedLine = focusedLine } } }
    private(set) var lastFocusedLine: Int?
    var commentingLine: Int?
    var commentDraft = ""

    init(page: PageRecord, review: ReviewBuild, imageURL: URL?) {
        self.page = page
        parsed = review.parsed
        fixes = review.fixes
        doubts = review.doubts
        secondName = review.doubts.first { $0.secondLabel != nil && $0.secondLabel != "Glossary" }?.secondLabel
        self.imageURL = imageURL
    }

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
