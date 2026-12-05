import CoreGraphics
import Foundation
import ImageIO
import Testing
@testable import NibCore

/// In `HTTPReaderTests` because `StubProtocol`'s shared state needs that suite's serialization.
extension HTTPReaderTests {
    /// The bodies of every request, in order, while `reply` answers them by prompt.
    final class Calls: @unchecked Sendable {
        var bodies: [[String: Any]] = []
        func stub(_ reply: @escaping (String) -> (Int, String)) {
            StubProtocol.handler = { [self] _ in
                bodies.append(StubProtocol.lastBody)
                let (code, content) = reply(Self.prompt(StubProtocol.lastBody))
                let body = try! JSONSerialization.data(withJSONObject: ["message": ["role": "assistant", "content": content]])
                return (code, body)
            }
        }
        static func prompt(_ body: [String: Any]) -> String { ((body["messages"] as? [[String: Any]])?.first?["content"] as? String) ?? "" }
        static func image(_ body: [String: Any]) -> CGImage? {
            guard let b64 = ((body["messages"] as? [[String: Any]])?.first?["images"] as? [String])?.first,
                  let data = Data(base64Encoded: b64), let src = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
            return CGImageSourceCreateImageAtIndex(src, 0, nil)
        }
    }

    static let threeLines = ParsedPage(parsing: "· Water the plants\n· Call Mara\n· Pay the rent", profile: .default)
    static let keyed = #"{"1":[50,100,600,200],"2":[50,300,500,400],"3":[50,500,400,600]}"#

    func close(_ a: NormalizedRect?, _ b: NormalizedRect) -> Bool {
        guard let a else { return false }
        return [a.x - b.x, a.y - b.y, a.width - b.width, a.height - b.height].allSatisfy { abs($0) < 1e-9 }
    }

    @Test func locatorBoxesLinesOnThePageThenWordsAndMarksInTheirLineCrop() async throws {
        let calls = Calls()
        calls.stub { prompt in
            prompt.contains("keyed by line number") ? (200, "```json\n\(Self.keyed)\n```")
                // Two hits: the one on the middle line (centre 500) wins over one on the line above.
                : (200, #"[{"bbox_2d":[100,50,300,250],"label":"word"},{"bbox_2d":[400,400,600,600],"label":"word"}]"#)
        }
        let flags = [DoubtFlag(line: 0, tokens: 2..<3, reason: .unclear), DoubtFlag(line: 1, tokens: 0..<0, reason: .unknownSignifier),
                     DoubtFlag(line: 2, tokens: 1..<1, reason: .disagreement(main: "", second: "now")),
                     DoubtFlag(line: 2, tokens: 0..<0, reason: .missingLine(second: "· Buy bread"))]
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: Self.threeLines, image: image, lines: [:])

        try #require(calls.bodies.count == 3, "one line call, one word call, one mark call; insertions need none")
        let lines = calls.bodies[0], word = calls.bodies[1], mark = calls.bodies[2]
        #expect(lines["model"] as? String == "qwen3-vl:8b-instruct")
        #expect(lines["think"] as? Bool == false)
        #expect(lines["stream"] as? Bool == false)
        #expect(lines["keep_alive"] as? String == "3m")
        let options = try #require(lines["options"] as? [String: Any])
        #expect(options["temperature"] as? Int == 0)
        #expect(options["num_ctx"] as? Int == 8192)
        #expect(options["num_predict"] as? Int == 2048)
        #expect(Calls.prompt(lines).contains("1. · Water the plants\n2. · Call Mara\n3. · Pay the rent"))
        #expect(Calls.prompt(lines).contains("from 1 to 3"))
        let page = try #require(Calls.image(lines))
        #expect((page.width, page.height) == (1000, 714), "the page goes at 1000 px long edge")

        #expect(Calls.prompt(word) == WordLocator.wordPrompt("plants", line: "· Water the plants"))
        #expect((word["options"] as? [String: Any])?["num_predict"] as? Int == 128)
        let line = NormalizedRect(x: 0.05, y: 0.1, width: 0.55, height: 0.1)
        let px = WordLocator.pixels(WordLocator.crop(line: line, pad: 0.1), width: 1400, height: 1000)
        let crop = try #require(Calls.image(word))
        #expect((crop.width, crop.height) == (Int(px.width), Int(px.height)), "the crop is the line padded by the median line height")
        #expect(Calls.prompt(mark) == WordLocator.markPrompt(line: "· Call Mara"))
        #expect(Calls.prompt(mark).contains("small handwritten symbol at the very start of the middle line"))

        #expect(located.lines.count == 3)
        #expect(located.lines[1] == NormalizedRect(x: 0.05, y: 0.3, width: 0.45, height: 0.1), "anchors are returned for storage")
        #expect(close(located.doubts[0], WordLocator.mapped([400, 400, 600, 600], from: WordLocator.normalized(px, width: 1400, height: 1000))))
        let markLine = NormalizedRect(x: 0.05, y: 0.3, width: 0.45, height: 0.1)
        let markArea = WordLocator.normalized(WordLocator.pixels(WordLocator.crop(line: markLine, pad: 0.1), width: 1400, height: 1000),
                                              width: 1400, height: 1000)
        #expect(close(located.doubts[1], WordLocator.mapped([400, 400, 600, 600], from: markArea)), "the mark itself, not its line")
        #expect(located.doubts[2] == nil)
        #expect(located.doubts[3] == nil)
    }

    @Test func storedLineAnchorsSkipTheLineCallAndInsertionsAloneCallNothing() async throws {
        let calls = Calls()
        calls.stub { _ in (200, #"[{"bbox_2d":[10,400,60,600],"label":"symbol"}]"#) }
        let anchors = [1: NormalizedRect(x: 0.05, y: 0.3, width: 0.45, height: 0.1)]
        let mark = DoubtFlag(line: 1, tokens: 0..<0, reason: .unknownSignifier)
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: [mark], page: Self.threeLines, image: image, lines: anchors)
        #expect(calls.bodies.count == 1, "the mark call only")
        #expect(located.lines == anchors)
        #expect(located.doubts[0] != nil)

        let insert = DoubtFlag(line: 0, tokens: 0..<0, reason: .missingLine(second: "· Buy bread"))
        let none = try await WordLocator(session: StubProtocol.session).boxes(for: [insert], page: Self.threeLines, image: image, lines: anchors)
        #expect(calls.bodies.count == 1, "with anchors stored, an insertion needs no call")
        #expect(none == LocatedBoxes(lines: anchors, doubts: [nil]))
    }

    @Test func aPageWithNothingToBoxStillGetsItsLineAnchors() async throws {
        let calls = Calls()
        calls.stub { _ in (200, Self.keyed) }
        let insert = DoubtFlag(line: 0, tokens: 0..<0, reason: .missingLine(second: "· Buy bread"))
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: [insert], page: Self.threeLines, image: image, lines: [:])
        #expect(calls.bodies.count == 1, "the line call only: the anchors mark the page as located")
        #expect(located.lines.count == 3)
        #expect(located.doubts == [nil])
        #expect(try await WordLocator(session: StubProtocol.session).boxes(for: [], page: ParsedPage(lines: []), image: image, lines: [:])
            == LocatedBoxes(), "an empty page: nothing to ask")
        #expect(calls.bodies.count == 1)
    }

    @Test func aWordNotFoundHasNoBox() async throws {
        let calls = Calls()
        calls.stub { $0.contains("keyed by line number") ? (200, Self.keyed) : (200, "[]") }
        let flag = DoubtFlag(line: 2, tokens: 0..<1, reason: .unclear)
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: [flag], page: Self.threeLines, image: image, lines: [:])
        #expect(located.doubts == [nil], "never its line's band")
        #expect(located.lines.count == 3)
    }

    @Test func errorsSayWhetherToRetry() async throws {
        let flag = DoubtFlag(line: 2, tokens: 0..<1, reason: .unclear)
        func boxes(_ model: String = WordLocator.defaultModel) async throws -> LocatedBoxes {
            try await WordLocator(model: model, session: StubProtocol.session).boxes(for: [flag], page: Self.threeLines, image: image, lines: [:])
        }
        let calls = Calls()
        calls.stub { _ in (404, "") }
        await #expect(throws: LocatorError.notInstalled("Ollama has no model qwen3-vl:8b-instruct")) { try await boxes() }
        calls.stub { _ in (500, "") }
        await #expect(throws: LocatorError.failed("Ollama HTTP 500")) { try await boxes() }
        calls.stub { _ in (503, "") }
        await #expect(throws: LocatorError.unavailable("Ollama is busy (HTTP 503)")) { try await boxes() }
        // Nothing listens on port 1.
        await #expect(throws: LocatorError.unavailable("Ollama is not reachable")) {
            try await WordLocator(baseURL: URL(string: "http://127.0.0.1:1")!).boxes(for: [flag], page: Self.threeLines, image: self.image, lines: [:])
        }
        let bad = Synthetic.temporaryFile("page.jpg")
        try Data("not an image".utf8).write(to: bad)
        defer { Synthetic.remove(bad) }
        await #expect(throws: LocatorError.failed("Could not load the page image")) {
            try await WordLocator(session: StubProtocol.session).boxes(for: [flag], page: Self.threeLines, image: bad, lines: [:])
        }

        // Cloud models are refused before any request: pages never leave the Mac.
        let cloud = Calls()
        cloud.stub { _ in (200, Self.keyed) }
        for name in ["gpt-oss:120b-cloud", "qwen3-vl:cloud"] {
            await #expect(throws: LocatorError.notInstalled("\(name) runs in Ollama's cloud; boxes only use local models")) { try await boxes(name) }
        }
        #expect(cloud.bodies.isEmpty)
    }

    @Test func aRefusedLineReplyIsFollowedByOneCallPerLineKeptInReadingOrder() async throws {
        let n = 12
        let page = ParsedPage(parsing: (1...n).map { "· Line \($0)" }.joined(separator: "\n"), profile: .default)
        // Evenly spaced boxes of one width, whatever the ink: the collapse seen on real dense pages.
        let collapsed = "{" + (1...n).map { #""\#($0)":[100,\#($0 * 70),900,\#($0 * 70 + 30)]"# }.joined(separator: ",") + "}"
        let flags = [DoubtFlag(line: 3, tokens: 0..<1, reason: .unclear)]
        let calls = Calls()
        calls.stub { prompt in
            if prompt.contains("keyed by line number") { return (200, collapsed) }
            guard let line = (1...n).first(where: { prompt.contains("Locate line \($0) on the page") }) else { return (200, "[]") }
            switch line {
            case 5: return (200, "[]") // not found
            case 6: return (200, #"[{"bbox_2d":[100,10,500,40]},{"bbox_2d":[100,410,500,440]}]"#) // two boxes: which one?
            case 9: return (200, #"[{"bbox_2d":[100,130,500,160],"label":"line 9"}]"#) // a repeat of line 2's text: out of order
            default: return (200, #"[{"bbox_2d":[100,\#(line * 60),500,\#(line * 60 + 30)],"label":"line \#(line)"}]"#)
            }
        }
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: page, image: image, lines: [:])
        try #require(calls.bodies.count == 1 + n + 1, "the line call, one call per line, then the word")
        let head = WordLocator.linesHead(page.lines.map(WordLocator.written))
        #expect(Calls.prompt(calls.bodies[1]).hasPrefix(head), "the same prefix as the line call, so Ollama reuses it")
        #expect(Calls.prompt(calls.bodies[1]).hasSuffix(#"Locate line 1 on the page. Output JSON only: [{"bbox_2d": [x1, y1, x2, y2], "label": "line 1"}]"#))
        #expect(((calls.bodies[1]["options"] as? [String: Any])?["num_predict"] as? Int) == 128)
        #expect(Set(located.lines.keys) == Set(0..<n).subtracting([4, 5, 8]))
        #expect(close(located.lines[3], NormalizedRect(x: 0.1, y: 0.24, width: 0.4, height: 0.03)))
        #expect(located.doubts[0] == nil, "the word reply is empty")
    }

    @Test func linesOutOfReadingOrderLoseTheirAnchor() {
        func box(_ y: Double) -> NormalizedRect { NormalizedRect(x: 0.1, y: y, width: 0.5, height: 0.03) }
        let boxes = [0: box(0.10), 1: box(0.14), 2: box(0.80), 3: box(0.22), 4: box(0.26), 5: box(0.30), 6: box(0.29)]
        // 2 jumped down the page; 6 sits a little above 5 (within half a line): kept.
        #expect(Set(WordLocator.inOrder(boxes).keys) == [0, 1, 3, 4, 5, 6])
        #expect(WordLocator.inOrder([:]).isEmpty)
        #expect(WordLocator.parseOne(#"[{"bbox_2d":[1,2,3,4]}]"#) == [1, 2, 3, 4])
        #expect(WordLocator.parseOne(#"[{"bbox_2d":[1,2,3,4]},{"bbox_2d":[1,5,3,8]}]"#) == nil)
        #expect(WordLocator.parseOne("[]") == nil)
    }

    @Test func lineRepliesSayWhyTheyWereRefused() {
        typealias R = WordLocator.LineRejection
        func why(_ reply: String, _ n: Int = 3) -> R? { if case let .failure(e) = WordLocator.checkLines(reply, count: n) { e } else { nil } }
        #expect(why("no boxes here") == .unparsable)
        #expect(why(#"{"1":[50,100,600,200],"2":[50,300,500,400]}"#) == .count(want: 3, got: 2))
        #expect(why(#"{"1":[50,100,600,200],"2":[],"4":[]}"#) == .missing(3))
        #expect(why(#"{"1":[50,100,600,200],"2":[50,900,600,1100],"3":[]}"#) == .invalid(2))
        #expect(why(Self.keyed) == nil)
        #expect(R.count(want: 3, got: 2).description == "count mismatch: 3 lines, 2 entries")
        let grid = "{" + (1...12).map { #""\#($0)":[100,\#($0 * 70),900,\#($0 * 70 + 30)]"# }.joined(separator: ",") + "}"
        #expect(why(grid, 12) == .collapsed)
        #expect(why(#"{"1":[],"2":[],"3":[]}"#) == .sparse(found: 0, of: 3), "right keys, every value empty")
        #expect(why(#"{"1":[50,100,600,200],"2":[],"3":[]}"#) == .sparse(found: 1, of: 3))
        #expect(why(#"{"1":[50,100,600,200],"2":[],"3":[50,500,400,600],"4":[]}"#, 4) == nil, "half the lines is enough")
        #expect(R.sparse(found: 0, of: 27).description == "0 of 27 lines found")
    }

    @Test func aReplyFindingUnderHalfTheLinesIsFollowedByOneCallPerLine() async throws {
        let calls = Calls()
        calls.stub { prompt in
            if prompt.contains("keyed by line number") { return (200, #"{"1":[],"2":[],"3":[]}"#) }
            let line = (1...3).first { prompt.contains("Locate line \($0) on the page") } ?? 0
            return (200, #"[{"bbox_2d":[100,\#(line * 200),500,\#(line * 200 + 50)],"label":"line \#(line)"}]"#)
        }
        let insert = DoubtFlag(line: 0, tokens: 0..<0, reason: .missingLine(second: "· Buy bread"))
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: [insert], page: Self.threeLines, image: image, lines: [:])
        #expect(calls.bodies.count == 4, "the line call, then one call per line")
        #expect(located.lines.count == 3)
    }

    @Test func aCropClampedAtThePageEdgeKeepsTheBoxNearestItsLine() async throws {
        // Lines at the very top and bottom: their crops are cut by the page edge, so the line is not at the crop's centre.
        let edges = #"{"1":[50,20,600,80],"2":[50,460,600,520],"3":[50,920,600,980]}"#
        let top = NormalizedRect(x: 0.05, y: 0.02, width: 0.55, height: 0.06), bottom = NormalizedRect(x: 0.05, y: 0.92, width: 0.55, height: 0.06)
        let topArea = WordLocator.normalized(WordLocator.pixels(WordLocator.crop(line: top, pad: 0.06), width: 1400, height: 1000), width: 1400, height: 1000)
        let bottomArea = WordLocator.normalized(WordLocator.pixels(WordLocator.crop(line: bottom, pad: 0.06), width: 1400, height: 1000),
                                                width: 1400, height: 1000)
        let topY = WordLocator.centre(of: top, in: topArea), bottomY = WordLocator.centre(of: bottom, in: bottomArea)
        #expect(topY < 400)
        #expect(bottomY > 600)
        // A hit at the crop's centre (a neighbouring line) and one on the line itself.
        func reply(_ y: Double) -> String { #"[{"bbox_2d":[400,450,600,550]},{"bbox_2d":[100,\#(Int(y) - 40),300,\#(Int(y) + 40)]}]"# }
        let calls = Calls()
        calls.stub { prompt in
            prompt.contains("keyed by line number") ? (200, edges) : (200, reply(prompt.contains("plants") ? topY : bottomY))
        }
        let flags = [DoubtFlag(line: 0, tokens: 2..<3, reason: .unclear), DoubtFlag(line: 2, tokens: 2..<3, reason: .unclear)]
        let located = try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: Self.threeLines, image: image, lines: [:])
        #expect(close(located.doubts[0], WordLocator.mapped([100, Double(Int(topY) - 40), 300, Double(Int(topY) + 40)], from: topArea)))
        #expect(close(located.doubts[1], WordLocator.mapped([100, Double(Int(bottomY) - 40), 300, Double(Int(bottomY) + 40)], from: bottomArea)))
    }

    @Test func cancellingALocateSendsNoFurtherRequests() async throws {
        final class Holder: @unchecked Sendable { var task: Task<LocatedBoxes, Error>? }
        let holder = Holder(), calls = Calls()
        calls.stub { prompt in
            if !prompt.contains("keyed by line number") { holder.task?.cancel() } // Off while the first word is asked
            return prompt.contains("keyed by line number") ? (200, Self.keyed) : (200, "[]")
        }
        let flags = (0..<3).map { DoubtFlag(line: $0, tokens: 0..<1, reason: .unclear) }
        let image = image, page = Self.threeLines
        let task = Task { try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: page, image: image, lines: [:]) }
        holder.task = task
        await #expect(throws: CancellationError.self) { try await task.value }
        #expect(calls.bodies.count == 2, "the line call and the word being asked; not the other two words")
    }

    @Test func ollamaModelsLeaveOutCloudModels() async throws {
        StubProtocol.handler = { _ in
            let tags = #"{"models":[{"name":"qwen3-vl:8b-instruct","size":6200000000},"#
                + #"{"name":"gpt-oss:120b-cloud","remote_model":"gpt-oss:120b","remote_host":"https://ollama.com:443","size":384},"#
                + #"{"name":"mirror:latest","remote_host":"https://ollama.com:443"},{"name":"other:cloud"}]}"#
            return (200, Data(tags.utf8))
        }
        #expect(try await OllamaReader(session: StubProtocol.session).models().map(\.name) == ["qwen3-vl:8b-instruct"])

        let calls = Calls()
        calls.stub { _ in (200, "text") }
        await #expect(throws: ReaderError.unavailable("gpt-oss:120b-cloud runs in Ollama's cloud; Nib only sends pages to local models")) {
            try await OllamaReader(model: "gpt-oss:120b-cloud", session: StubProtocol.session).read(image: self.image, prompt: "p", attachments: [])
        }
        #expect(calls.bodies.isEmpty, "no request sent")
    }

    @Test func lineRepliesAreValidatedNotRepaired() {
        #expect(WordLocator.parseLines(Self.keyed, count: 3)?.count == 3)
        #expect(WordLocator.parseLines(#"{"1":[50,100,600,200],"2":[],"3":[50,500,400,600]}"#, count: 3)?[1] == .some(nil))
        #expect(WordLocator.parseLines(#"{"1":[50,100,600,200],"2":[50,300,500,400]}"#, count: 3) == nil, "count mismatch")
        #expect(WordLocator.parseLines(#"{"0":[50,100,600,200],"1":[],"2":[]}"#, count: 3) == nil, "keys must be 1...count")
        #expect(WordLocator.parseLines(Self.keyed.dropLast() + #","4":[50,700,400,800]}"#, count: 3) == nil, "no keys beyond count")
        #expect(WordLocator.parseLines(#"[{"bbox_2d":[50,100,600,200],"label":"1"},{"bbox_2d":[],"label":"2"},{"bbox_2d":[],"label":"3"},"#
            + #"{"bbox_2d":[],"label":"4"}]"#, count: 3) == nil, "no labels beyond count")
        #expect(WordLocator.parseLines(#"{"1":[50,100,1200,200],"2":[],"3":[]}"#, count: 3) == nil, "outside 0-1000")
        #expect(WordLocator.parseLines(#"{"1":[600,100,50,200],"2":[],"3":[]}"#, count: 3) == nil, "x1 < x2")
        #expect(WordLocator.parseLines(#"{"1":[50,100,600],"2":[],"3":[]}"#, count: 3) == nil, "four numbers")
        #expect(WordLocator.parseLines("I could not find the lines.", count: 3) == nil)
        #expect(WordLocator.parseLines(#"[{"bbox_2d":[1,2,3,4],"label":"1"},{"bbox_2d":[1,2,3,4],"label":"1"}]"#, count: 2) == nil, "duplicate label")
        func even(_ k: Int) -> [[Double]] { (0..<k).map { i -> [Double] in [100, Double(i * 70), 900, Double(i * 70 + 30)] } }
        let staggered = (0..<20).map { i -> [Double] in [Double(i * 11), 0, 500 + Double(i * 11), 10] }
        #expect(!WordLocator.collapsed(even(8)))
        #expect(WordLocator.collapsed(even(9)))
        #expect(!WordLocator.collapsed(staggered))
    }

    @Test func aPageOfFullWidthLinesIsNotCollapsedButAnEvenTilingIs() {
        // Healthy: 20 full-width lines on one x-range (as on a dense prose page), spaced by the ink: headings, blank
        // lines, tall and short writing.
        let steps: [Double] = [40, 37, 44, 70, 36, 41, 38, 46, 35, 80, 42, 37, 45, 39, 72, 36, 43, 40, 47]
        var y = 30.0, healthy: [[Double]] = [[53, y, 948, y + 32]]
        for s in steps {
            y += s
            let x2: Double = 948 + Double(Int(y) % 2), y2: Double = y + 28 + Double(Int(y) % 9)
            healthy.append([53, y, x2, y2])
        }
        #expect(!WordLocator.collapsed(healthy))
        // Collapsed: the same x-range tiled at one step, give or take a unit of rounding.
        let tiled = (0..<24).map { i -> [Double] in
            let top = Double(i * 41 + i % 2)
            return [53, top, 948, top + 40]
        }
        #expect(WordLocator.collapsed(tiled))
        // An even run broken by a real gap every few lines is ink, not a tiling.
        let runs = (0..<24).map { i -> [Double] in let top = Double(i * 41 + (i / 6) * 30); return [53, top, 948, top + 41] }
        #expect(!WordLocator.collapsed(runs))
    }

    @Test func wordRepliesKeepTheBoxNearestTheMiddleLine() {
        let reply = #"[{"bbox_2d":[10,20,30,40],"label":"word"},{"bbox_2d":[10,450,90,560],"label":"word"},{"bbox_2d":[5,5,1,1]}]"#
        #expect(WordLocator.parseWord(reply, nearY: 500) == [10, 450, 90, 560])
        #expect(WordLocator.parseWord(reply, nearY: 0) == [10, 20, 30, 40])
        #expect(WordLocator.parseWord(#"{"bbox_2d":[10,20,30,40],"label":"word"}"#, nearY: 500) == [10, 20, 30, 40])
        #expect(WordLocator.parseWord("[]", nearY: 500) == nil)
        #expect(WordLocator.parseWord("not there", nearY: 500) == nil)
    }

    @Test func cropPaddingAndMappingRoundTrip() {
        let line = NormalizedRect(x: 0.2, y: 0.4, width: 0.5, height: 0.05)
        let crop = WordLocator.crop(line: line, pad: 0.05)
        #expect(close(crop, NormalizedRect(x: 0.19, y: 0.35, width: 0.52, height: 0.15)))
        #expect(close(WordLocator.crop(line: NormalizedRect(x: 0, y: 0.01, width: 1, height: 0.05), pad: 0.05),
                      NormalizedRect(x: 0, y: 0, width: 1, height: 0.11)), "clamped to the page")
        // Whole pixels, grown outwards, cover the requested area.
        let px = WordLocator.pixels(crop, width: 1333, height: 2000)
        let area = WordLocator.normalized(px, width: 1333, height: 2000)
        #expect(area.x <= crop.x)
        #expect(area.y <= crop.y)
        #expect(area.x + area.width >= crop.x + crop.width - 1e-12)
        #expect(close(WordLocator.mapped([0, 0, 1000, 1000], from: area), area))
        // A page box seen in crop units maps back to itself.
        let word = NormalizedRect(x: 0.3, y: 0.41, width: 0.1, height: 0.04)
        let x0: Double = (word.x - area.x) / area.width * 1000, y0: Double = (word.y - area.y) / area.height * 1000
        let x1: Double = x0 + word.width / area.width * 1000, y1: Double = y0 + word.height / area.height * 1000
        let inCrop = [x0, y0, x1, y1]
        #expect(close(WordLocator.mapped(inCrop, from: area), word))
    }
}

@Suite struct WordBoxPlanTests {
    @Test func aClickedWordWaitsForItsPagesDoubtsAndNeverRetriesFailedLines() {
        typealias P = WordBoxPlan
        func plan(anchors: Bool = false, doubts: Bool = false, failed: Bool = false, busy: Bool = false) -> P {
            P.plan(hasAnchors: anchors, doubtsPending: doubts, linesFailed: failed, lineCallInFlight: busy)
        }
        #expect(plan(anchors: true) == .ground, "stored anchors: one word call")
        #expect(plan(anchors: true, doubts: true) == .ground)
        // Anchors stored here would mark the page located while its doubts were never boxed.
        #expect(plan(doubts: true) == .waitForPipeline)
        #expect(plan() == .anchorFirst, "a reviewed page, or one with nothing to box: its anchors are all there is")
        #expect(plan(failed: true) == .none, "lines failed this launch: not n more line calls per click")
        #expect(plan(doubts: true, failed: true) == .none)
        #expect(plan(busy: true) == .none, "one line call per page at a time")
    }
}
