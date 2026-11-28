import Foundation

/// Where a word's box came from, best first.
public enum BoxSource: String, Sendable, Hashable, Codable {
    case vision, reader, lineBand
}

public struct LocatedBox: Sendable, Hashable, Codable {
    public var rect: NormalizedRect
    public var source: BoxSource

    public init(rect: NormalizedRect, source: BoxSource) {
        self.rect = rect
        self.source = source
    }
}

/// Maps detected word boxes onto transcript tokens, and the main-reader fallback for a word with no box.
public enum WordBoxAlignment {
    /// A box per transcript token (`[line][token]`), nil where no detected word matches.
    ///
    /// Tokens and detected words are each flattened in reading order and aligned with one monotonic fuzzy match,
    /// so a line Vision missed leaves its tokens unmatched and a line Vision merged with the next still maps word by word.
    /// Line correspondence falls out of the word matches (`lineBands` uses it).
    // ponytail: O(tokens × words) table; a page is a few hundred of each.
    public static func tokenBoxes(page: ParsedPage, words: [WordBox]) -> [[NormalizedRect?]] {
        var out = page.lines.map { [NormalizedRect?](repeating: nil, count: $0.tokens.count) }
        let tokens = page.lines.enumerated().flatMap { l, line in line.tokens.indices.map { (l, $0, Words.normalized(line.tokens[$0].text)) } }
        let detected = words.map { Words.normalized($0.text) }
        let n = tokens.count, m = detected.count
        guard n > 0, m > 0 else { return out }

        let sim = tokens.map { t in detected.map { similarity(t.2, $0) } }
        var best = Array(repeating: Array(repeating: 0.0, count: m + 1), count: n + 1)
        for i in stride(from: n - 1, through: 0, by: -1) {
            for j in stride(from: m - 1, through: 0, by: -1) {
                let take = sim[i][j] >= matchThreshold ? best[i + 1][j + 1] + sim[i][j] : -1
                best[i][j] = max(take, best[i + 1][j], best[i][j + 1])
            }
        }
        var i = 0, j = 0
        while i < n, j < m {
            if sim[i][j] >= matchThreshold, best[i][j] == best[i + 1][j + 1] + sim[i][j] {
                out[tokens[i].0][tokens[i].1] = words[j].rect
                i += 1; j += 1
            } else if best[i][j] == best[i + 1][j] { i += 1 } else { j += 1 }
        }
        return out
    }

    /// A full-width band per transcript line: from its boxed words where it has any, otherwise interpolated
    /// between the nearest boxed lines above and below (or an even split of the page when nothing is boxed).
    public static func lineBands(tokenBoxes: [[NormalizedRect?]]) -> [NormalizedRect] {
        let count = tokenBoxes.count
        let known: [(top: Double, bottom: Double)?] = tokenBoxes.map { boxes in
            let rects = boxes.compactMap { $0 }
            guard let top = rects.map(\.y).min(), let bottom = rects.map({ $0.y + $0.height }).max() else { return nil }
            return (top, bottom)
        }
        var out: [NormalizedRect] = []
        var i = 0
        while i < count {
            if let k = known[i] {
                out.append(NormalizedRect(x: 0, y: k.top, width: 1, height: k.bottom - k.top))
                i += 1
                continue
            }
            let start = i
            while i < count, known[i] == nil { i += 1 }
            let top = start > 0 ? known[start - 1]!.bottom : 0
            let bottom = i < count ? known[i]!.top : 1
            let step = max(0, bottom - top) / Double(i - start)
            for g in 0..<(i - start) {
                out.append(NormalizedRect(x: 0, y: top + Double(g) * step, width: 1, height: step))
            }
        }
        return out
    }

    /// The smallest rect holding all of `rects`.
    public static func union(_ rects: [NormalizedRect]) -> NormalizedRect? {
        guard let minX = rects.map(\.x).min(), let minY = rects.map(\.y).min(),
              let maxX = rects.map({ $0.x + $0.width }).max(), let maxY = rects.map({ $0.y + $0.height }).max() else { return nil }
        return NormalizedRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
    }

    // MARK: - Asking the main reader

    /// The request for one word's position on the page crop.
    public static func positionPrompt(word: String, line: String) -> String {
        """
        Find the handwritten word "\(word)" on this page image. It is part of the line: "\(line)".
        Reply with only a JSON object giving the word's bounding box as fractions of the image width and height, \
        measured from the top-left corner, for example: {"x":0.12,"y":0.40,"w":0.08,"h":0.03}
        If you cannot find the word, reply with only: {"found":false}
        """
    }

    /// Parses the reply to `positionPrompt`: exactly one JSON object with numeric x, y, w, h inside the image
    /// (a surrounding code fence is tolerated). Anything else, including `{"found":false}`, is nil.
    public static func parsePosition(_ reply: String) -> NormalizedRect? {
        var text = reply.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.hasPrefix("```") {
            let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
            guard lines.count >= 3, lines.last?.trimmingCharacters(in: .whitespaces) == "```" else { return nil }
            text = lines.dropFirst().dropLast().joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard text.hasPrefix("{"), text.hasSuffix("}"),
              let object = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any],
              Set(object.keys) == ["x", "y", "w", "h"] else { return nil }
        let values = ["x", "y", "w", "h"].compactMap { key -> Double? in
            guard let n = object[key] as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() else { return nil }
            return n.doubleValue
        }
        guard values.count == 4 else { return nil }
        let (x, y, w, h) = (values[0], values[1], values[2], values[3])
        let slack = 0.001
        guard x >= 0, y >= 0, w > 0, h > 0, x + w <= 1 + slack, y + h <= 1 + slack else { return nil }
        return NormalizedRect(x: x, y: y, width: min(w, 1 - x), height: min(h, 1 - y))
    }

    // MARK: -

    static let matchThreshold = 0.5

    /// 1 for equal normalized words, falling with edit distance; 0 when either is empty.
    static func similarity(_ a: String, _ b: String) -> Double {
        guard !a.isEmpty, !b.isEmpty else { return 0 }
        return 1 - Double(Words.editDistance(a, b)) / Double(max(a.count, b.count))
    }
}
