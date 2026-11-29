import CoreGraphics
import Foundation

/// Where a doubt's box came from.
public enum BoxSource: String, Sendable, Hashable, Codable {
    /// The word itself, grounded in a crop around its line.
    case word
    /// The whole line: a line-level doubt, or a word the model could not find in its line.
    case line
}

public struct LocatedBox: Sendable, Hashable, Codable {
    public var rect: NormalizedRect
    public var source: BoxSource

    public init(rect: NormalizedRect, source: BoxSource) {
        self.rect = rect
        self.source = source
    }
}

/// Boxes for doubts from a local grounding model (Qwen3-VL on Ollama): one call boxes the transcript's lines on the
/// page, then one call per doubtful word boxes it in a crop around its line. Replies are validated, never repaired:
/// a page whose line reply is invalid twice gets no boxes, and a word the model cannot find gets its line's box.
public struct WordLocator: BoxLocator {
    public static let defaultModel = "qwen3-vl:8b-instruct"
    public var model: String
    public var baseURL: URL
    var session: URLSession

    public init(model: String = WordLocator.defaultModel, baseURL: URL = URL(string: "http://127.0.0.1:11434")!,
                session: URLSession = .shared) {
        self.model = model
        self.baseURL = baseURL
        self.session = session
    }

    /// The page goes to the line call at this long edge; larger was no better and slower.
    static let pageEdge = 1000
    /// Every image costs ~1,100 tokens; with a page of line boxes as the answer, 8K is ample.
    static let contextTokens = 8192

    /// One entry per flag, in order; nil where no box would be right. Line-level flags (empty token range) get the line box.
    /// - Parameter image: the page crop the transcript was read from.
    /// - Throws: `ReaderError.unavailable` when Ollama or the model is missing, so callers keep the boxes they have.
    public func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL) async throws -> [LocatedBox?] {
        let none = [LocatedBox?](repeating: nil, count: flags.count)
        guard !flags.isEmpty, !page.lines.isEmpty, let cg = try? PageImaging.load(image, maxEdge: ReaderImages.maxEdge),
              let lines = try await lineBoxes(page, cg) else { return none }
        let heights = lines.compactMap { $0?.height }.sorted()
        guard !heights.isEmpty else { return none }
        let pad = heights[heights.count / 2] // a line above and below: crops off the target line were the only misses
        var out: [LocatedBox?] = []
        for flag in flags {
            guard lines.indices.contains(flag.line), let line = lines[flag.line] else { out.append(nil); continue }
            let tokens = page.lines[flag.line].tokens, span = flag.tokens.clamped(to: 0..<tokens.count)
            guard !span.isEmpty else { out.append(LocatedBox(rect: line, source: .line)); continue }
            let word = tokens[span].map(\.text).joined(separator: " ")
            let rect = try await wordBox(word, lineText: Self.written(page.lines[flag.line]), line: line, pad: pad, in: cg)
            out.append(rect.map { LocatedBox(rect: $0, source: .word) } ?? LocatedBox(rect: line, source: .line))
        }
        return out
    }

    // MARK: - Calls

    /// A box per transcript line (nil where the model could not find it), or nil when both reply formats were invalid.
    func lineBoxes(_ page: ParsedPage, _ cg: CGImage) async throws -> [NormalizedRect?]? {
        let jpeg = try PageImaging.readerJPEG(cg, maxEdge: Self.pageEdge)
        let lines = page.lines.map(Self.written)
        for native in [false, true] {
            guard let reply = try await ask(Self.linesPrompt(lines, native: native), jpeg, maxTokens: 2048),
                  let boxes = Self.parseLines(reply, count: lines.count) else { continue }
            return boxes
        }
        return nil
    }

    /// The word's box in page coordinates, or nil when the model did not find it.
    func wordBox(_ word: String, lineText: String, line: NormalizedRect, pad: Double, in cg: CGImage) async throws -> NormalizedRect? {
        let px = Self.pixels(Self.crop(line: line, pad: pad), width: cg.width, height: cg.height)
        let crop = Self.normalized(px, width: cg.width, height: cg.height) // exactly the area sent
        guard let image = cg.cropping(to: px),
              let reply = try await ask(Self.wordPrompt(word, line: lineText), try PageImaging.readerJPEG(image), maxTokens: 128)
        else { return nil }
        let centre = (line.y + line.height / 2 - crop.y) / crop.height * 1000
        return Self.parseWord(reply, nearY: centre).map { Self.mapped($0, from: crop) }
    }

    /// The model's answer; nil for a cut-off or failed call (no boxes rather than a guess). Unavailability throws.
    private func ask(_ prompt: String, _ jpeg: Data, maxTokens: Int) async throws -> String? {
        do {
            return try await OllamaReader.chat(baseURL, session, model: model, prompt: prompt, images: [jpeg.base64EncodedString()],
                                               options: ["temperature": 0, "num_ctx": Self.contextTokens, "num_predict": maxTokens])
        } catch let error as ReaderError {
            throw error
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            return nil
        }
    }

    // MARK: - Prompts

    /// A line as written on the paper: its marks, then its words (no `[?]`).
    static func written(_ line: ParsedLine) -> String {
        [line.marks, line.text].filter { !$0.isEmpty }.joined(separator: " ")
    }

    /// Keyed JSON was the only format that always returned the right count; Qwen's native list is the retry.
    static func linesPrompt(_ lines: [String], native: Bool) -> String {
        let n = lines.count
        let head = "This journal page has \(n) handwritten lines, transcribed below in order (numbered).\n"
            + lines.enumerated().map { "\($0 + 1). \($1)" }.joined(separator: "\n") + "\n\n"
        if native {
            return head + #"Locate each numbered line of handwriting on the page. Output JSON only, one entry per line in order: "#
                + #"[{"bbox_2d": [x1, y1, x2, y2], "label": "1"}, {"bbox_2d": [x1, y1, x2, y2], "label": "2"}, ...]"#
                + #"; use "bbox_2d": [] for a line you cannot find."#
        }
        return head + "For each numbered line, give the box around that line's handwriting on the page. Reply with only a JSON object "
            + #"keyed by line number, {"1":[x1,y1,x2,y2],"2":[x1,y1,x2,y2],...} in 0-1000 coordinates, one key per line "#
            + "from 1 to \(n); use [] for a line you cannot find."
    }

    static func wordPrompt(_ word: String, line: String) -> String {
        #"Locate the handwritten word "\#(word)" in the middle line of this image, which reads "\#(line)". "#
            + #"Output JSON only: [{"bbox_2d": [x1, y1, x2, y2], "label": "word"}]"#
    }

    // MARK: - Replies (0-1000 coordinates relative to the image sent)

    /// Line boxes from a keyed `{"1": [...]}` or native `[{"bbox_2d": [...], "label": "1"}]` reply, normalized to the page.
    /// nil unless it has exactly the keys 1...count, each `[]` or a valid box, and is not collapsed.
    static func parseLines(_ reply: String, count: Int) -> [NormalizedRect?]? {
        var raw: [String: Any] = [:]
        switch json(reply) {
        case let keyed as [String: Any]: raw = keyed
        case let list as [[String: Any]]:
            for entry in list {
                guard let label = entry["label"], raw.updateValue(entry["bbox_2d"] ?? [], forKey: "\(label)") == nil else { return nil }
            }
        default: return nil
        }
        guard raw.count == count else { return nil }
        var boxes: [[Double]?] = []
        for i in 1..<count + 1 {
            guard let value = raw["\(i)"] as? [Any] else { return nil }
            if value.isEmpty { boxes.append(nil); continue }
            guard let box = valid(value) else { return nil }
            boxes.append(box)
        }
        let found = boxes.compactMap { $0 }
        guard !collapsed(found) else { return nil }
        return boxes.map { $0.map { mapped($0, from: NormalizedRect(x: 0, y: 0, width: 1, height: 1)) } }
    }

    /// Qwen sometimes ignores the ink and returns evenly spaced boxes of one width. Healthy pages share an x-range
    /// (10-unit bins) across 2-4 lines; collapsed ones across 18-27.
    static func collapsed(_ boxes: [[Double]]) -> Bool {
        var shared: [[Int]: Int] = [:]
        for b in boxes { shared[[Int(b[0] / 10), Int(b[2] / 10)], default: 0] += 1 }
        return (shared.values.max() ?? 0) > 8
    }

    /// The valid `bbox_2d` nearest `nearY` (vertical centre, crop units): the crop also holds a line above and below.
    static func parseWord(_ reply: String, nearY: Double) -> [Double]? {
        let entries: [[String: Any]] = switch json(reply) {
        case let list as [[String: Any]]: list
        case let one as [String: Any]: [one]
        default: []
        }
        return entries.compactMap { ($0["bbox_2d"] as? [Any]).flatMap(valid) }
            .min { abs(($0[1] + $0[3]) / 2 - nearY) < abs(($1[1] + $1[3]) / 2 - nearY) }
    }

    /// Four numbers inside 0...1000 with x1 < x2 and y1 < y2.
    static func valid(_ value: [Any]) -> [Double]? {
        let b = value.compactMap { ($0 as? NSNumber)?.doubleValue }
        guard value.count == 4, b.count == 4, b.allSatisfy({ (0...1000).contains($0) }), b[0] < b[2], b[1] < b[3] else { return nil }
        return b
    }

    /// The JSON in a reply, without a Markdown fence around it.
    static func json(_ reply: String) -> Any? {
        guard let start = reply.firstIndex(where: { $0 == "{" || $0 == "[" }),
              let end = reply.lastIndex(where: { $0 == "}" || $0 == "]" }), start < end else { return nil }
        return try? JSONSerialization.jsonObject(with: Data(reply[start...end].utf8))
    }

    // MARK: - Geometry

    /// The line's box widened by 1% of the page each side and `pad` above and below, inside the page.
    static func crop(line: NormalizedRect, pad: Double) -> NormalizedRect {
        let x0 = max(0, line.x - 0.01), x1 = min(1, line.x + line.width + 0.01)
        let y0 = max(0, line.y - pad), y1 = min(1, line.y + line.height + pad)
        return NormalizedRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
    }

    /// `rect` grown to whole pixels of a `width` x `height` image.
    static func pixels(_ rect: NormalizedRect, width: Int, height: Int) -> CGRect {
        let w = Double(width), h = Double(height)
        let x0 = (rect.x * w).rounded(.down), y0 = (rect.y * h).rounded(.down)
        let x1 = ((rect.x + rect.width) * w).rounded(.up), y1 = ((rect.y + rect.height) * h).rounded(.up)
        return CGRect(x: x0, y: y0, width: max(1, x1 - x0), height: max(1, y1 - y0))
    }

    static func normalized(_ p: CGRect, width: Int, height: Int) -> NormalizedRect {
        let w = Double(width), h = Double(height)
        return NormalizedRect(x: p.minX / w, y: p.minY / h, width: p.width / w, height: p.height / h)
    }

    /// A 0-1000 box in an image showing `area` of the page, in page coordinates.
    static func mapped(_ b: [Double], from area: NormalizedRect) -> NormalizedRect {
        NormalizedRect(x: area.x + b[0] / 1000 * area.width, y: area.y + b[1] / 1000 * area.height,
                       width: (b[2] - b[0]) / 1000 * area.width, height: (b[3] - b[1]) / 1000 * area.height)
    }
}
