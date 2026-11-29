import Foundation

/// Where a word's box came from, best first.
public enum BoxSource: String, Sendable, Hashable, Codable {
    /// The word's own Vision box.
    case vision
    /// Between the Vision boxes of its matched neighbours on the same line, split by character counts.
    case interpolated
    /// The word's own stretch of ink, cut from its line's ink row at clear word gaps (`InkLayout`).
    case ink
    /// The whole line, from its Vision words or its ink row: the word is somewhere on it.
    case lineBand
}

extension WordBox {
    /// Stored boxes for doubts keyed by line and text, in reading order: the k-th doubt with a line and text takes the
    /// k-th stored box with them. When the counts differ (a word repeated on a line and only some copies boxed), none
    /// of those doubts gets a box: there is no telling which copy a box belongs to.
    public static func matched(_ keys: [(line: Int, text: String)], in boxes: [WordBox]) -> [NormalizedRect?] {
        func key(_ line: Int, _ text: String) -> String { "\(line)\u{0}\(text)" }
        let stored = Dictionary(grouping: boxes) { key($0.line, $0.text) }
        let wanted = Dictionary(grouping: keys) { key($0.line, $0.text) }.mapValues(\.count)
        var seen: [String: Int] = [:]
        return keys.map { k in
            let id = key(k.line, k.text), n = seen[id, default: 0]
            seen[id] = n + 1
            guard let s = stored[id], s.count == wanted[id] else { return nil }
            return s[n].rect
        }
    }
}

public struct LocatedBox: Sendable, Hashable, Codable {
    public var rect: NormalizedRect
    public var source: BoxSource

    public init(rect: NormalizedRect, source: BoxSource) {
        self.rect = rect
        self.source = source
    }
}

/// Maps detected word boxes onto transcript tokens. A box is either right or absent: nothing is guessed.
public enum WordBoxAlignment {
    /// A box per transcript token (`[line][token]`), nil where no detected word matches.
    ///
    /// Tokens and detected words are each flattened in reading order and aligned with one monotonic match,
    /// so a line Vision missed leaves its tokens unmatched and a line Vision merged with the next still maps word by word.
    /// Matching is strict (`score`), and a transcript line keeps only the matches on its anchor: the detected line
    /// holding most of them, and only when that is at least two words or the whole line. Vision reads bleed-through
    /// from the other side of the page as lines of short junk words; a stray match there must not place a line.
    // ponytail: O(tokens × words) table; a page is a few hundred of each.
    public static func tokenBoxes(page: ParsedPage, words: [WordBox]) -> [[NormalizedRect?]] {
        var out = page.lines.map { [NormalizedRect?](repeating: nil, count: $0.tokens.count) }
        let tokens = page.lines.enumerated().flatMap { l, line in line.tokens.indices.map { (l, $0, Words.normalized(line.tokens[$0].text)) } }
        let detected = words.map { Words.normalized($0.text) }
        let n = tokens.count, m = detected.count
        guard n > 0, m > 0 else { return out }

        let sim = tokens.map { t in detected.map { score(t.2, $0) } }
        var best = Array(repeating: Array(repeating: 0.0, count: m + 1), count: n + 1)
        for i in stride(from: n - 1, through: 0, by: -1) {
            for j in stride(from: m - 1, through: 0, by: -1) {
                let take = sim[i][j] > 0 ? best[i + 1][j + 1] + sim[i][j] : -1
                best[i][j] = max(take, best[i + 1][j], best[i][j + 1])
            }
        }
        var matched: [Int: [(token: Int, word: Int)]] = [:]
        var i = 0, j = 0
        while i < n, j < m {
            if sim[i][j] > 0, best[i][j] == best[i + 1][j + 1] + sim[i][j] {
                matched[tokens[i].0, default: []].append((tokens[i].1, j))
                i += 1; j += 1
            } else if best[i][j] == best[i + 1][j] { i += 1 } else { j += 1 }
        }
        for (line, pairs) in matched {
            let byDetectedLine = Dictionary(grouping: pairs) { words[$0.word].line }
            guard let anchor = byDetectedLine.values.max(by: { $0.count < $1.count }),
                  anchor.count >= 2 || anchor.count == page.lines[line].tokens.count else { continue }
            for p in anchor { out[line][p.token] = words[p.word].rect }
        }
        return out
    }

    /// A full-width band per transcript line from its boxed words; nil for a line with none.
    public static func lineBands(tokenBoxes: [[NormalizedRect?]]) -> [NormalizedRect?] {
        tokenBoxes.map { boxes in union(boxes.compactMap { $0 }).map { NormalizedRect(x: 0, y: $0.y, width: 1, height: $0.height) } }
    }

    /// Where the words `span` sit between the nearest boxed words either side of them on their line: the gap between
    /// those two boxes, split by character counts (a space before each word). nil without both neighbours.
    public static func between(_ span: Range<Int>, of line: ParsedLine, boxes: [NormalizedRect?]) -> NormalizedRect? {
        guard !span.isEmpty, span.upperBound <= boxes.count, boxes.count == line.tokens.count,
              let left = boxes[..<span.lowerBound].lastIndex(where: { $0 != nil }),
              let right = boxes[span.upperBound...].firstIndex(where: { $0 != nil }),
              let a = boxes[left], let b = boxes[right], b.x > a.x + a.width else { return nil }
        func width(_ r: Range<Int>) -> Double { line.tokens[r].reduce(0) { $0 + Double($1.text.count + 1) } }
        let total = width(left + 1..<right) + 1 // and the space before the right neighbour
        let start = width(left + 1..<span.lowerBound) + 1, end = start + width(span) - 1
        let x0 = a.x + a.width, gap = b.x - x0
        let top = min(a.y, b.y), bottom = max(a.y + a.height, b.y + b.height)
        return NormalizedRect(x: x0 + gap * start / total, y: top, width: gap * (end - start) / total, height: bottom - top)
    }

    /// The smallest rect holding all of `rects`.
    public static func union(_ rects: [NormalizedRect]) -> NormalizedRect? {
        guard let minX = rects.map(\.x).min(), let minY = rects.map(\.y).min(),
              let maxX = rects.map({ $0.x + $0.width }).max(), let maxY = rects.map({ $0.y + $0.height }).max() else { return nil }
        return NormalizedRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
    }

    // MARK: -

    /// A transcript word's match score against a detected word, 0 for no match. Words under four letters must be
    /// equal and single letters never match: junk read from bleed-through matches short words too easily.
    static func score(_ token: String, _ word: String) -> Double {
        guard token.count >= 2 else { return 0 }
        if token == word { return 1 }
        guard token.count >= 4 else { return 0 }
        let s = similarity(token, word)
        return s >= 0.75 ? s : 0
    }

    /// 1 for equal normalized words, falling with edit distance; 0 when either is empty.
    static func similarity(_ a: String, _ b: String) -> Double {
        guard !a.isEmpty, !b.isEmpty else { return 0 }
        return 1 - Double(Words.editDistance(a, b)) / Double(max(a.count, b.count))
    }
}
