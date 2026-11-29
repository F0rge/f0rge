import Foundation

/// Boxes for doubtful words: Vision first, then one question to the main reader per unboxed word, then the line band.
public struct WordLocator: Sendable {
    public var detector: any WordBoxDetector
    /// The main reader, asked only for words Vision could not box. nil skips that step.
    public var reader: (any Reader)?

    public init(detector: any WordBoxDetector = VisionWordBoxDetector(), reader: (any Reader)?) {
        self.detector = detector
        self.reader = reader
    }

    /// One box per flag, in order. Line-level flags (empty token range) get the line band.
    /// - Parameter image: the page crop the transcript was read from.
    public func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL) async -> [LocatedBox] {
        let words = (try? await detector.detect(image: image)) ?? []
        let tokenBoxes = WordBoxAlignment.tokenBoxes(page: page, words: words)
        let bands = WordBoxAlignment.lineBands(tokenBoxes: tokenBoxes)
        var out: [LocatedBox] = []
        for flag in flags {
            guard !page.lines.isEmpty else {
                out.append(LocatedBox(rect: NormalizedRect(x: 0, y: 0, width: 1, height: 1), source: .lineBand))
                continue
            }
            let line = min(max(flag.line, 0), page.lines.count - 1)
            let tokens = flag.tokens.clamped(to: 0..<page.lines[line].tokens.count)
            if let rect = WordBoxAlignment.union(tokens.compactMap { tokenBoxes[line][$0] }) {
                out.append(LocatedBox(rect: rect, source: .vision))
            } else if !tokens.isEmpty, let rect = await ask(word: page.lines[line].tokens[tokens].map(\.text).joined(separator: " "),
                                                             line: page.lines[line].text, image: image) {
                out.append(LocatedBox(rect: rect, source: .reader))
            } else {
                out.append(LocatedBox(rect: bands[line], source: .lineBand))
            }
        }
        return out
    }

    private func ask(word: String, line: String, image: URL) async -> NormalizedRect? {
        guard let reader, let reply = try? await reader.read(image: image, prompt: WordBoxAlignment.positionPrompt(word: word, line: line),
                                                             attachments: []) else { return nil }
        return WordBoxAlignment.parsePosition(reply)
    }
}
