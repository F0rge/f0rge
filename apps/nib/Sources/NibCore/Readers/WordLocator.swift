import Foundation

/// Boxes for doubtful words, from the page alone: the word's Vision box, else its word in the ink, else the gap
/// between its Vision-boxed neighbours, else its line's band. A word whose line cannot be placed gets no box
/// rather than a guess.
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
        let ink: [InkLayout.Line?] = await Task.detached(priority: .userInitiated) {
            guard let cg = try? PageImaging.load(image, maxEdge: InkLayout.workingEdge) else { return [] }
            return InkLayout(image: cg).lines(page: page, visionBands: bands, tokenBoxes: tokenBoxes)
        }.value
        return flags.map { flag in
            guard page.lines.indices.contains(flag.line) else { return nil }
            let line = page.lines[flag.line], boxes = tokenBoxes[flag.line]
            let inkLine = ink.indices.contains(flag.line) ? ink[flag.line] : nil
            let tokens = flag.tokens.clamped(to: 0..<line.tokens.count)
            if !tokens.isEmpty, tokens.allSatisfy({ boxes[$0] != nil }), let rect = WordBoxAlignment.union(tokens.compactMap { boxes[$0] }) {
                return LocatedBox(rect: rect, source: .vision)
            }
            // Measured ink beats a gap split by character counts.
            if !tokens.isEmpty, let inkTokens = inkLine?.tokens, let rect = WordBoxAlignment.union(Array(inkTokens[tokens])) {
                return LocatedBox(rect: rect, source: .ink)
            }
            if let rect = WordBoxAlignment.between(tokens, of: line, boxes: boxes) {
                return LocatedBox(rect: rect, source: .interpolated)
            }
            // The ink row covers the whole line, ascenders to descenders, and only as wide as its writing.
            return (inkLine?.band ?? bands[flag.line]).map { LocatedBox(rect: $0, source: .lineBand) }
        }
    }
}
