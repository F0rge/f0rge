import CoreGraphics
import Foundation
import OSLog

/// Box placement: counts and reasons only, never transcript text.
let boxLog = Logger(subsystem: "com.f0rge.nib", category: "boxes")

/// Boxes for doubts from a local grounding model (Qwen3-VL on Ollama): one call boxes the transcript's lines on the
/// page, then one call per doubtful word or line-start mark boxes it in a crop around its line. Line boxes are only crop
/// anchors (a third drift off their line on real pages); every returned doubt box is grounded on its target or nil.
/// Replies are validated, never repaired: a line that cannot be boxed gets no anchor, and its doubts no box.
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

    /// - Parameter image: the page crop the transcript was read from.
    public func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL, lines known: [Int: NormalizedRect],
                      progress: @escaping @Sendable (Int) -> Void) async throws -> LocatedBoxes {
        if OllamaReader.isCloud(model) { throw LocatorError.notInstalled("\(model) runs in Ollama's cloud; boxes only use local models") }
        var out = LocatedBoxes(lines: known, doubts: Array(repeating: nil, count: flags.count))
        let targets = flags.map { Self.target($0, in: page) }
        // Lines are boxed even with nothing to box yet: stored anchors mark the page as located, and any word clicked
        // later is grounded in its line crop.
        guard out.lines.isEmpty || targets.contains(where: { $0 != nil }), !page.lines.isEmpty else { return out }
        let cg: CGImage
        do { cg = try PageImaging.load(image, maxEdge: ReaderImages.maxEdge) } catch { throw LocatorError.failed("Could not load the page image") }
        if out.lines.isEmpty { out.lines = try await lineBoxes(page, cg) }
        for (i, flag) in flags.enumerated() {
            defer { progress(i + 1) }
            guard let prompt = targets[i], let line = out.lines[flag.line] else { continue }
            out.doubts[i] = try await box(prompt, crop: Self.lineCrop(line, among: out.lines), line: line, in: cg)
        }
        return out
    }

    /// The area a line's doubts are grounded in: its anchor with one median line height above and below (crops off the
    /// target line were the only misses) and 1% of the page each side. Also what Review shows zoomed for a word with no box.
    public static func lineCrop(_ line: NormalizedRect, among lines: [Int: NormalizedRect]) -> NormalizedRect {
        let heights = lines.values.map(\.height).sorted()
        return crop(line: line, pad: heights.isEmpty ? line.height : heights[heights.count / 2])
    }

    /// The grounding prompt for a flag's word(s) or line-start mark; nil for an insertion (nothing on the page to box).
    static func target(_ flag: DoubtFlag, in page: ParsedPage) -> String? {
        guard page.lines.indices.contains(flag.line) else { return nil }
        let line = page.lines[flag.line], text = written(line)
        switch flag.kind {
        case .mark: return markPrompt(line: text)
        case .words:
            let span = flag.tokens.clamped(to: 0..<line.tokens.count)
            return span.isEmpty ? nil : wordPrompt(line.tokens[span].map(\.text).joined(separator: " "), line: text)
        case .insertWords, .insertLine: return nil
        }
    }

    // MARK: - Calls

    /// A box per transcript line the model found, keyed by line. One call boxes every line (most pages, ~20 s); on a
    /// dense page the model instead fits an even grid that drifts a line every few lines (4 of 6 failing real pages
    /// collapsed, 2 ran past the page bottom), or answers `[]` for most lines (3 real pages: every line), so a refused reply
    /// is followed by one grounding call per line (the page and transcript are a cached prefix: ~1.3 s a line). Lines out of reading order are dropped: no anchor rather than a
    /// wrong one. Empty when nothing could be boxed.
    func lineBoxes(_ page: ParsedPage, _ cg: CGImage) async throws -> [Int: NormalizedRect] {
        let jpeg = try Self.jpeg(cg, maxEdge: Self.pageEdge)
        let lines = page.lines.map(Self.written)
        if let reply = try await ask(Self.linesPrompt(lines), jpeg, maxTokens: 2048) {
            switch Self.checkLines(reply, count: lines.count) {
            case let .success(boxes):
                return boxes.enumerated().reduce(into: [:]) { keyed, box in keyed[box.offset] = box.element }
            case let .failure(why):
                boxLog.info("Line reply for \(lines.count) lines refused: \(why.description, privacy: .public); boxing each line")
            }
        } else {
            boxLog.info("Line reply for \(lines.count) lines: no usable answer; boxing each line")
        }
        var each: [Int: NormalizedRect] = [:]
        for i in lines.indices {
            guard let reply = try await ask(Self.linePrompt(lines, i), jpeg, maxTokens: 128), let box = Self.parseOne(reply) else { continue }
            each[i] = Self.mapped(box, from: NormalizedRect(x: 0, y: 0, width: 1, height: 1))
        }
        let kept = Self.inOrder(each)
        boxLog.info("Boxed \(kept.count) of \(lines.count) lines one by one (\(each.count - kept.count) out of order)")
        return kept
    }

    /// The target's box in page coordinates, grounded in a crop of its line; nil when the model did not find it.
    func box(_ prompt: String, crop area: NormalizedRect, line: NormalizedRect, in cg: CGImage) async throws -> NormalizedRect? {
        let px = Self.pixels(area, width: cg.width, height: cg.height)
        let crop = Self.normalized(px, width: cg.width, height: cg.height) // exactly the area sent
        guard let image = cg.cropping(to: px), let reply = try await ask(prompt, try Self.jpeg(image), maxTokens: 128) else { return nil }
        return Self.parseWord(reply, nearY: Self.centre(of: line, in: crop)).map { Self.mapped($0, from: crop) }
    }

    /// The model's answer; nil for a cut-off or unexpected reply (no boxes rather than a guess).
    /// Every request goes through here, so a cancelled locate (boxes turned Off) sends nothing more.
    private func ask(_ prompt: String, _ jpeg: Data, maxTokens: Int) async throws -> String? {
        try Task.checkCancellation()
        let model = model
        do {
            return try await OllamaReader.chat(baseURL, session, model: model, prompt: prompt, images: [jpeg.base64EncodedString()],
                                               options: ["temperature": 0, "num_ctx": Self.contextTokens, "num_predict": maxTokens]) { code in
                switch code {
                case 404: throw LocatorError.notInstalled("Ollama has no model \(model)")
                case 429, 503: throw LocatorError.unavailable("Ollama is busy (HTTP \(code))")
                default: throw LocatorError.failed("Ollama HTTP \(code)") // never the body
                }
            }
        } catch where Task.isCancelled {
            throw CancellationError() // a request cut short by cancelling comes back as URLError.cancelled
        } catch let ReaderError.unavailable(reason) {
            throw LocatorError.unavailable(reason) // not reachable
        } catch let error as LocatorError {
            throw error
        } catch is CancellationError {
            throw CancellationError()
        } catch is URLError {
            throw LocatorError.failed("Ollama request failed")
        } catch {
            return nil
        }
    }

    static func jpeg(_ image: CGImage, maxEdge: Int = 2000) throws -> Data {
        do { return try PageImaging.readerJPEG(image, maxEdge: maxEdge) } catch { throw LocatorError.failed("Could not encode the page image") }
    }

    // MARK: - Prompts

    /// A line as written on the paper: its marks, then its words (no `[?]`).
    static func written(_ line: ParsedLine) -> String {
        [line.marks, line.text].filter { !$0.isEmpty }.joined(separator: " ")
    }

    static func linesHead(_ lines: [String]) -> String {
        "This journal page has \(lines.count) handwritten lines, transcribed below in order (numbered).\n"
            + lines.enumerated().map { "\($0 + 1). \($1)" }.joined(separator: "\n") + "\n\n"
    }

    /// Keyed JSON was the only format that always returned the right count.
    static func linesPrompt(_ lines: [String]) -> String {
        linesHead(lines) + "For each numbered line, give the box around that line's handwriting on the page. Reply with only a JSON object "
            + #"keyed by line number, {"1":[x1,y1,x2,y2],"2":[x1,y1,x2,y2],...} in 0-1000 coordinates, one key per line "#
            + "from 1 to \(lines.count); use [] for a line you cannot find."
    }

    /// One line (0-based `index`), after the same head as `linesPrompt`, so Ollama reuses the page and transcript.
    static func linePrompt(_ lines: [String], _ index: Int) -> String {
        linesHead(lines) + #"Locate line \#(index + 1) on the page. Output JSON only: [{"bbox_2d": [x1, y1, x2, y2], "label": "line \#(index + 1)"}]"#
    }

    static func wordPrompt(_ word: String, line: String) -> String {
        #"Locate the handwritten word "\#(word)" in the middle line of this image, which reads "\#(line)". "#
            + #"Output JSON only: [{"bbox_2d": [x1, y1, x2, y2], "label": "word"}]"#
    }

    static func markPrompt(line: String) -> String {
        #"Locate the small handwritten symbol at the very start of the middle line of this image, which reads "\#(line)". "#
            + #"Output JSON only: [{"bbox_2d": [x1, y1, x2, y2], "label": "symbol"}]"#
    }

    // MARK: - Replies (0-1000 coordinates relative to the image sent)

    /// Why a line reply was refused: numbers only, safe to log publicly.
    enum LineRejection: Error, Equatable, CustomStringConvertible {
        /// No JSON object or list in the reply, or a list entry without a label (or a label twice).
        case unparsable
        /// It had `got` entries for `want` lines.
        case count(want: Int, got: Int)
        /// Line `n` (1-based) is missing or not a list.
        case missing(Int)
        /// Line `n`'s box is not four numbers in 0...1000 with x1 < x2 and y1 < y2.
        case invalid(Int)
        /// Boxes stacked at even steps on one x-range (`collapsed`).
        case collapsed
        /// Under half the lines boxed; the rest `[]`.
        case sparse(found: Int, of: Int)

        var description: String {
            switch self {
            case .unparsable: "unparsable"
            case let .count(want, got): "count mismatch: \(want) lines, \(got) entries"
            case let .missing(n): "line \(n) missing"
            case let .invalid(n): "line \(n) box invalid"
            case .collapsed: "collapsed grid"
            case let .sparse(found, of): "\(found) of \(of) lines found"
            }
        }
    }

    /// Line boxes from a keyed `{"1": [...]}` or native `[{"bbox_2d": [...], "label": "1"}]` reply, normalized to the page.
    /// nil unless it has exactly the keys 1...count, each `[]` or a valid box, boxes at least half the lines and is not collapsed.
    static func parseLines(_ reply: String, count: Int) -> [NormalizedRect?]? { try? checkLines(reply, count: count).get() }

    /// `parseLines` with the reason a reply was refused.
    static func checkLines(_ reply: String, count: Int) -> Result<[NormalizedRect?], LineRejection> {
        var raw: [String: Any] = [:]
        switch json(reply) {
        case let keyed as [String: Any]: raw = keyed
        case let list as [[String: Any]]:
            for entry in list {
                guard let label = entry["label"], raw.updateValue(entry["bbox_2d"] ?? [], forKey: "\(label)") == nil else { return .failure(.unparsable) }
            }
        default: return .failure(.unparsable)
        }
        guard raw.count == count else { return .failure(.count(want: count, got: raw.count)) }
        var boxes: [[Double]?] = []
        for i in 1..<count + 1 {
            guard let value = raw["\(i)"] as? [Any] else { return .failure(.missing(i)) }
            if value.isEmpty { boxes.append(nil); continue }
            guard let box = valid(value) else { return .failure(.invalid(i)) }
            boxes.append(box)
        }
        let found = boxes.compactMap { $0 }
        // A dense page can come back with the right keys and every value `[]`; at temperature 0 it would every launch.
        guard found.count * 2 >= count else { return .failure(.sparse(found: found.count, of: count)) }
        guard !collapsed(found) else { return .failure(.collapsed) }
        return .success(boxes.map { $0.map { mapped($0, from: NormalizedRect(x: 0, y: 0, width: 1, height: 1)) } })
    }

    /// Qwen sometimes ignores the ink and tiles the page with boxes of one x-range at an even step (spike page p43:
    /// 18-27 boxes on one x-range, evenly spaced). Healthy pages also share an x-range: the left edge on 5-24 lines (one
    /// real page put all 24 at x1 = 53), the whole x-range on at most 4 on the spike pages, more on a page of full-width
    /// lines. Their spacing follows the ink (ascenders, headings, blank lines), so collapse = more than 8 boxes on one
    /// x-range (10-unit bins) whose centres step evenly (within 5% or 2 units of their median step) 8 times in a row.
    static func collapsed(_ boxes: [[Double]]) -> Bool {
        let groups = Dictionary(grouping: boxes) { "\(Int($0[0] / 10)) \(Int($0[2] / 10))" }.values
        return groups.contains { group in
            guard group.count > 8 else { return false }
            let ys = group.map { ($0[1] + $0[3]) / 2 }.sorted()
            let gaps = zip(ys.dropFirst(), ys).map { $0 - $1 }
            let step = gaps.sorted()[gaps.count / 2], slack = max(2, step * 0.05)
            var run = 0, longest = 0
            for gap in gaps {
                run = abs(gap - step) <= slack ? run + 1 : 0
                longest = max(longest, run)
            }
            return longest >= 8
        }
    }

    /// The one valid `bbox_2d` in a reply; nil when there is none or more than one (no telling which is the line).
    static func parseOne(_ reply: String) -> [Double]? {
        let entries: [[String: Any]] = switch json(reply) {
        case let list as [[String: Any]]: list
        case let one as [String: Any]: [one]
        default: []
        }
        let boxes = entries.compactMap { ($0["bbox_2d"] as? [Any]).flatMap(valid) }
        return boxes.count == 1 ? boxes[0] : nil
    }

    /// The most lines that run top to bottom in line order (a line's centre at most half its height above the previous
    /// line's): a line boxed out of order (on real pages, one whose text repeats an earlier line's) loses its anchor.
    /// Ties keep the earlier lines.
    // ponytail: O(n²) longest chain; pages have ~30 lines.
    static func inOrder(_ boxes: [Int: NormalizedRect]) -> [Int: NormalizedRect] {
        let keys = boxes.keys.sorted()
        func centre(_ k: Int) -> Double { boxes[k]!.y + boxes[k]!.height / 2 }
        func follows(_ a: Int, _ b: Int) -> Bool { centre(b) >= centre(a) - boxes[b]!.height / 2 }
        var length = [Int](repeating: 1, count: keys.count), previous = [Int](repeating: -1, count: keys.count)
        for j in keys.indices {
            for i in 0..<j where follows(keys[i], keys[j]) && length[i] + 1 > length[j] {
                length[j] = length[i] + 1
                previous[j] = i
            }
        }
        guard var at = length.indices.max(by: { length[$0] < length[$1] }) else { return [:] }
        var out: [Int: NormalizedRect] = [:]
        while at >= 0 {
            out[keys[at]] = boxes[keys[at]]
            at = previous[at]
        }
        return out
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

    /// The line's vertical centre in the crop's 0-1000 units: 500 unless the crop is clamped at the page top or bottom.
    static func centre(of line: NormalizedRect, in crop: NormalizedRect) -> Double {
        (line.y + line.height / 2 - crop.y) / crop.height * 1000
    }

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
