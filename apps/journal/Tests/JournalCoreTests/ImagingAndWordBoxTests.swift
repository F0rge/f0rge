import CoreGraphics
import Foundation
import Testing
@testable import JournalCore

/// Real Vision text recognition is skipped when `CI` is set: its results depend on the OS recognition models, not this code,
/// so these tests run on a developer Mac only.
let skipRealVision = ProcessInfo.processInfo.environment["CI"] != nil

struct ImagingTests {
    /// 200×100 white with a red square at the top-left.
    func marked() -> CGImage {
        let ctx = Synthetic.canvas(200, 100)
        ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 80, width: 20, height: 20)) // y-up: top edge
        return ctx.makeImage()!
    }

    @Test func rotateClockwise() {
        let image = marked()
        #expect(Synthetic.pixel(image, 5, 5).r == 255 && Synthetic.pixel(image, 5, 5).g == 0)
        let cw = PageImaging.rotated(image, quarterTurns: 1)
        #expect((cw.width, cw.height) == (100, 200))
        #expect(Synthetic.pixel(cw, 94, 5).g == 0, "top-left mark moves to top-right")
        let half = PageImaging.rotated(image, quarterTurns: 2)
        #expect(Synthetic.pixel(half, 194, 94).g == 0)
        let ccw = PageImaging.rotated(image, quarterTurns: -1)
        #expect(Synthetic.pixel(ccw, 5, 194).g == 0)
    }

    @Test func loadAppliesEXIFOrientationAndKeepsOriginal() throws {
        let url = try Synthetic.writeJPEG(marked(), orientation: 6) // "right": display rotated 90° clockwise
        defer { Synthetic.remove(url) }
        let before = try Data(contentsOf: url)
        let upright = try PageImaging.load(url)
        #expect((upright.width, upright.height) == (100, 200))
        #expect(try Data(contentsOf: url) == before)
        let small = try PageImaging.load(url, maxEdge: 50)
        #expect(max(small.width, small.height) == 50)
    }

    @Test func gutterAndSplit() {
        let ctx = Synthetic.canvas(1000, 600)
        ctx.setFillColor(CGColor(gray: 0.3, alpha: 1))
        ctx.fill(CGRect(x: 540, y: 0, width: 12, height: 600)) // shadowed gutter right of centre
        let spread = ctx.makeImage()!
        #expect(PageImaging.looksLikeSpread(spread))
        let g = PageImaging.gutter(spread)
        #expect(abs(g - 0.546) < 0.01)
        let (left, right) = PageImaging.split(spread, at: g)
        #expect(left.width + right.width == 1000)
        #expect(abs(left.width - 546) <= 5)
        #expect(left.height == 600 && right.height == 600)
        #expect(PageImaging.split(spread, at: 0).left.width == 100, "split is clamped")
    }

    @Test func readerJPEGDownscales() throws {
        let big = Synthetic.canvas(4000, 3000).makeImage()!
        let data = try PageImaging.readerJPEG(big)
        let url = Synthetic.temporaryFile("reader.jpg")
        defer { Synthetic.remove(url) }
        try data.write(to: url)
        let decoded = try PageImaging.load(url)
        #expect((decoded.width, decoded.height) == (2000, 1500))
    }

    @Test(.disabled(if: skipRealVision, "real Vision recognition")) func detectsSidewaysText() {
        let page = Synthetic.page(["Pick up the dry cleaning", "Book a table for Friday", "Send the parcel to Mara"])
        #expect(PageImaging.suggestedQuarterTurns(page) == 0)
        let sideways = PageImaging.rotated(page, quarterTurns: 3)
        #expect(PageImaging.suggestedQuarterTurns(sideways) == 1)
    }
}

struct WordBoxTests {
    @Test(.disabled(if: skipRealVision, "real Vision recognition")) func visionFindsTopLeftWordBoxes() async throws {
        let url = try Synthetic.writeJPEG(Synthetic.page(["Buy oranges tomorrow", "Call Tomas about garden", "Finish the quarterly report"]))
        defer { Synthetic.remove(url) }
        let words = try await VisionWordBoxDetector().detect(image: url)
        #expect(words.count >= 9)
        let first = try #require(words.first { $0.text.lowercased().contains("oranges") })
        let last = try #require(words.first { $0.text.lowercased().contains("report") })
        #expect(first.line < last.line)
        #expect(first.rect.y < last.rect.y, "top-left origin: earlier lines have smaller y")
        #expect(first.rect.y < 0.3 && last.rect.y > 0.3)
        #expect(words.allSatisfy { $0.rect.x >= 0 && $0.rect.y >= 0 && $0.rect.x + $0.rect.width <= 1.001 && $0.rect.y + $0.rect.height <= 1.001 })
        let buy = try #require(words.first { $0.text == "Buy" })
        #expect(buy.rect.x < first.rect.x, "word ranges give separate boxes")
    }

    func box(_ text: String, line: Int, x: Double) -> WordBox {
        WordBox(text: text, rect: NormalizedRect(x: x, y: 0.1 + Double(line) * 0.1, width: 0.1, height: 0.04), line: line)
    }

    @Test func alignsAroundAMissingLineAndMisreads() {
        let page = ParsedPage(parsing: "· Buy oranges tomorrow\nCall Tomas about garden\n· Finish the report\nx Walk the dog", profile: .default)
        // Vision missed line 1, misread "tomorrow", and merged lines 2 and 3 into one detected line.
        let words = [
            box("Buy", line: 0, x: 0.1), box("oranges", line: 0, x: 0.2), box("tomorow", line: 0, x: 0.3),
            box("Finish", line: 2, x: 0.1), box("the", line: 2, x: 0.2), box("report", line: 2, x: 0.3),
            box("Walk", line: 2, x: 0.5), box("the", line: 2, x: 0.6), box("dog", line: 2, x: 0.7),
        ]
        let boxes = WordBoxAlignment.tokenBoxes(page: page, words: words)
        #expect(boxes[0].allSatisfy { $0 != nil })
        #expect(boxes[0][2]?.x == 0.3, "fuzzy match boxes the misread word")
        #expect(boxes[1].allSatisfy { $0 == nil })
        #expect(boxes[2].map { $0?.x } == [0.1, 0.2, 0.3])
        #expect(boxes[3].map { $0?.x } == [0.5, 0.6, 0.7])

        let bands = WordBoxAlignment.lineBands(tokenBoxes: boxes)
        #expect(bands.count == 4)
        #expect(abs(bands[1].y - 0.14) < 1e-9 && abs(bands[1].height - 0.16) < 1e-9, "missing line sits between its neighbours")
        #expect(bands[1].width == 1)
    }

    @Test func bandsWithoutAnyBoxSplitThePage() {
        let bands = WordBoxAlignment.lineBands(tokenBoxes: [[nil], [nil, nil], [nil], [nil]])
        #expect(bands.map(\.y) == [0, 0.25, 0.5, 0.75])
    }

    @Test func parsesOnlyStrictPositionReplies() {
        #expect(WordBoxAlignment.parsePosition(#"{"x":0.1,"y":0.2,"w":0.05,"h":0.03}"#) == NormalizedRect(x: 0.1, y: 0.2, width: 0.05, height: 0.03))
        #expect(WordBoxAlignment.parsePosition("```json\n{\"x\":0.1,\"y\":0.2,\"w\":0.05,\"h\":0.03}\n```") != nil)
        #expect(WordBoxAlignment.parsePosition(#"{"found":false}"#) == nil)
        #expect(WordBoxAlignment.parsePosition(#"Sure! {"x":0.1,"y":0.2,"w":0.05,"h":0.03}"#) == nil)
        #expect(WordBoxAlignment.parsePosition(#"{"x":0.9,"y":0.2,"w":0.5,"h":0.03}"#) == nil)
        #expect(WordBoxAlignment.parsePosition(#"{"x":120,"y":40,"w":30,"h":10}"#) == nil)
        #expect(WordBoxAlignment.parsePosition(#"{"x":0.1,"y":0.2,"w":0.05,"h":0.03,"note":"hi"}"#) == nil)
        #expect(WordBoxAlignment.parsePosition(#"{"x":true,"y":0.2,"w":0.05,"h":0.03}"#) == nil)
        #expect(WordBoxAlignment.parsePosition(#"{"x":0.1,"y":0.2,"w":0,"h":0.03}"#) == nil)
    }

    struct FixedDetector: WordBoxDetector {
        var words: [WordBox]
        func detect(image: URL) async throws -> [WordBox] { words }
    }

    struct FixedReader: Reader {
        var reply: String
        var name: String { "fixed" }
        func read(image: URL, prompt: String, attachments: [URL]) async throws -> String { reply }
    }

    @Test func locatorFallsBackFromVisionToReaderToBand() async {
        let page = ParsedPage(parsing: "· Buy oranges\nCall Tomas", profile: .default)
        let detector = FixedDetector(words: [box("Buy", line: 0, x: 0.1), box("oranges", line: 0, x: 0.2)])
        let flags = [
            DoubtFlag(line: 0, tokens: 1..<2, reason: .unclear),
            DoubtFlag(line: 1, tokens: 1..<2, reason: .unclear),
            DoubtFlag(line: 1, tokens: 0..<0, reason: .unknownSignifier),
        ]
        let image = URL(filePath: "/nonexistent.jpg")
        let withReader = WordLocator(detector: detector, reader: FixedReader(reply: #"{"x":0.3,"y":0.5,"w":0.1,"h":0.04}"#))
        let boxes = await withReader.boxes(for: flags, page: page, image: image)
        #expect(boxes.map(\.source) == [.vision, .reader, .lineBand])
        #expect(boxes[0].rect.x == 0.2)
        #expect(boxes[1].rect == NormalizedRect(x: 0.3, y: 0.5, width: 0.1, height: 0.04))

        let badReader = WordLocator(detector: detector, reader: FixedReader(reply: "It is near the middle."))
        #expect(await badReader.boxes(for: flags, page: page, image: image).map(\.source) == [.vision, .lineBand, .lineBand])
    }
}
