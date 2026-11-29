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

    @Test func locatorBoxesLinesOnThePageThenWordsInTheirLineCrop() async throws {
        let calls = Calls()
        calls.stub { prompt in
            prompt.contains("keyed by line number") ? (200, "```json\n\(Self.keyed)\n```")
                // Two hits: the one on the middle line (centre 500) wins over one on the line above.
                : (200, #"[{"bbox_2d":[100,50,300,250],"label":"word"},{"bbox_2d":[400,400,600,600],"label":"word"}]"#)
        }
        let flags = [DoubtFlag(line: 0, tokens: 2..<3, reason: .unclear), DoubtFlag(line: 1, tokens: 0..<0, reason: .unknownSignifier)]
        let boxes = try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: Self.threeLines, image: image)

        #expect(calls.bodies.count == 2, "one line call, one word call; the line flag needs no call")
        let lines = calls.bodies[0], word = calls.bodies[1]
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

        let area = WordLocator.normalized(px, width: 1400, height: 1000)
        #expect(boxes[0]?.source == .word)
        #expect(close(boxes[0]?.rect, WordLocator.mapped([400, 400, 600, 600], from: area)))
        #expect(boxes[1] == LocatedBox(rect: NormalizedRect(x: 0.05, y: 0.3, width: 0.45, height: 0.1), source: .line))
    }

    @Test func aWordNotFoundGetsItsLineAndAMissingModelThrows() async throws {
        let calls = Calls()
        calls.stub { $0.contains("keyed by line number") ? (200, Self.keyed) : (200, "[]") }
        let flag = DoubtFlag(line: 2, tokens: 0..<1, reason: .unclear)
        let boxes = try await WordLocator(session: StubProtocol.session).boxes(for: [flag], page: Self.threeLines, image: image)
        #expect(boxes == [LocatedBox(rect: NormalizedRect(x: 0.05, y: 0.5, width: 0.35, height: 0.1), source: .line)])

        calls.stub { _ in (404, "") }
        await #expect(throws: ReaderError.unavailable("Ollama has no model qwen3-vl:8b-instruct")) {
            try await WordLocator(session: StubProtocol.session).boxes(for: [flag], page: Self.threeLines, image: self.image)
        }
    }

    @Test func aCollapsedReplyIsRetriedInTheNativeFormatThenGivenUp() async throws {
        let n = 12
        let page = ParsedPage(parsing: (1...n).map { "· Line \($0)" }.joined(separator: "\n"), profile: .default)
        // Evenly spaced boxes of one width, whatever the ink: the collapse seen on a real page.
        let collapsed = "{" + (1...n).map { #""\#($0)":[100,\#($0 * 70),900,\#($0 * 70 + 30)]"# }.joined(separator: ",") + "}"
        let native = "[" + (1...n).map { #"{"bbox_2d":[\#(100 + $0 * 3),\#($0 * 70),\#(500 + $0 * 30),\#($0 * 70 + 30)],"label":"\#($0)"}"# }
            .joined(separator: ",") + "]"
        let flags = [DoubtFlag(line: 3, tokens: 0..<0, reason: .unknownSignifier)]
        let calls = Calls()
        calls.stub { $0.contains("keyed by line number") ? (200, collapsed) : (200, native) }
        let boxes = try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: page, image: image)
        #expect(calls.bodies.count == 2)
        #expect(Calls.prompt(calls.bodies[1]).contains(#""label": "1""#))
        #expect(close(boxes[0]?.rect, NormalizedRect(x: 0.112, y: 0.28, width: 0.508, height: 0.03)))

        let again = Calls()
        again.stub { _ in (200, collapsed) }
        #expect(try await WordLocator(session: StubProtocol.session).boxes(for: flags, page: page, image: image) == [nil])
        #expect(again.bodies.count == 2, "one retry, then no boxes for the page")
    }

    @Test func lineRepliesAreValidatedNotRepaired() {
        #expect(WordLocator.parseLines(Self.keyed, count: 3)?.count == 3)
        #expect(WordLocator.parseLines(#"{"1":[50,100,600,200],"2":[],"3":[50,500,400,600]}"#, count: 3)?[1] == .some(nil))
        #expect(WordLocator.parseLines(#"{"1":[50,100,600,200],"2":[50,300,500,400]}"#, count: 3) == nil, "count mismatch")
        #expect(WordLocator.parseLines(#"{"0":[50,100,600,200],"1":[],"2":[]}"#, count: 3) == nil, "keys must be 1...count")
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
