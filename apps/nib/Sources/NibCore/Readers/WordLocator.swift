import Foundation

/// Boxes for doubtful words from Vision alone: the word's own box, else the gap between its boxed neighbours,
/// else its line's band. A word on a line Vision did not find gets no box rather than a guess.
public struct WordLocator: Sendable {
    public var detector: any WordBoxDetector

    public init(detector: any WordBoxDetector = VisionWordBoxDetector()) {
        self.detector = detector
    }

    /// One entry per flag, in order; nil where no box would be right. Line-level flags (empty token range) get the line band.
    /// - Parameter image: the page crop the transcript was read from.
    public func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL) async -> [LocatedBox?] {
        let words = (try? await detector.detect(image: image)) ?? []
        let tokenBoxes = WordBoxAlignment.tokenBoxes(page: page, words: words)
        let bands = WordBoxAlignment.lineBands(tokenBoxes: tokenBoxes)
        return flags.map { flag in
            guard page.lines.indices.contains(flag.line) else { return nil }
            let line = page.lines[flag.line], boxes = tokenBoxes[flag.line]
            let tokens = flag.tokens.clamped(to: 0..<line.tokens.count)
            if !tokens.isEmpty, tokens.allSatisfy({ boxes[$0] != nil }), let rect = WordBoxAlignment.union(tokens.compactMap { boxes[$0] }) {
                return LocatedBox(rect: rect, source: .vision)
            }
            if let rect = WordBoxAlignment.between(tokens, of: line, boxes: boxes) {
                return LocatedBox(rect: rect, source: .interpolated)
            }
            return bands[flag.line].map { LocatedBox(rect: $0, source: .lineBand) }
        }
    }
}
