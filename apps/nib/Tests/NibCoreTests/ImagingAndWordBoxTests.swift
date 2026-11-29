import CoreGraphics
import Foundation
import Testing
@testable import NibCore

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

    func close(_ a: NormalizedRect?, _ b: NormalizedRect) -> Bool {
        guard let a else { return false }
        return [a.x - b.x, a.y - b.y, a.width - b.width, a.height - b.height].allSatisfy { abs($0) < 1e-9 }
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
        #expect(boxes[0][2]?.x == 0.3, "a close misread still matches")
        #expect(boxes[1].allSatisfy { $0 == nil })
        #expect(boxes[2].map { $0?.x } == [0.1, 0.2, 0.3])
        #expect(boxes[3].map { $0?.x } == [0.5, 0.6, 0.7])

        let bands = WordBoxAlignment.lineBands(tokenBoxes: boxes)
        #expect(bands.count == 4)
        #expect(close(bands[0], NormalizedRect(x: 0, y: 0.1, width: 1, height: 0.04)))
        #expect(bands[1] == nil, "a line Vision missed has no band: guessing its height put boxes on blank paper")
    }

    /// Regression: Vision reads bleed-through as lines of short junk ("ot", "ont"), which matched short transcript words
    /// at the old 0.5 similarity and dragged a line Vision missed onto the ghost line.
    @Test func bleedThroughDoesNotPlaceAMissedLine() async {
        let page = ParsedPage(parsing: "· Buy oranges tomorrow\n· Meet Ana at the pier on Monday\n· Walk the dog", profile: .default)
        let words = [
            box("Buy", line: 0, x: 0.1), box("oranges", line: 0, x: 0.2), box("tomorrow", line: 0, x: 0.3),
            // Vision missed line 1; this is the back of the page showing through, read as text.
            box("29nl", line: 1, x: 0.1), box("ot", line: 1, x: 0.2), box("the", line: 1, x: 0.3), box("ont", line: 1, x: 0.4), box("y69", line: 1, x: 0.5),
            box("Walk", line: 2, x: 0.1), box("the", line: 2, x: 0.2), box("dog", line: 2, x: 0.3),
        ]
        let boxes = WordBoxAlignment.tokenBoxes(page: page, words: words)
        #expect(boxes[1].allSatisfy { $0 == nil })
        #expect(boxes[2].map { $0?.x } == [0.1, 0.2, 0.3])
        let located = await WordLocator(detector: FixedDetector(words: words))
            .boxes(for: [DoubtFlag(line: 1, tokens: 2..<3, reason: .unclear), DoubtFlag(line: 1, tokens: 0..<0, reason: .unknownSignifier)],
                   page: page, image: URL(filePath: "/nonexistent.jpg"))
        #expect(located == [nil, nil], "no box beats a box on the wrong line")
    }

    @Test func shortWordsMustMatchExactly() {
        #expect(WordBoxAlignment.score("at", "ot") == 0)
        #expect(WordBoxAlignment.score("on", "ont") == 0)
        #expect(WordBoxAlignment.score("a", "a") == 0)
        #expect(WordBoxAlignment.score("the", "the") == 1)
        #expect(WordBoxAlignment.score("tomorrow", "tomorow") > 0.8)
        #expect(WordBoxAlignment.score("about", "abt") == 0)
    }

    struct FixedDetector: WordBoxDetector {
        var words: [WordBox]
        func detect(image: URL) async throws -> [WordBox] { words }
    }

    /// The doubtful word is usually the one Vision misread, so it has no match of its own; its matched neighbours
    /// bound where it is. Before, such a word went to the main reader for a guessed position.
    @Test func locatorPlacesAWordBetweenItsNeighbours() async {
        let page = ParsedPage(parsing: "· Call Tomas about the garden\nx Walk the dog", profile: .default)
        let words = [
            WordBox(text: "Call", rect: NormalizedRect(x: 0.10, y: 0.20, width: 0.08, height: 0.04), line: 0),
            WordBox(text: "Tomas", rect: NormalizedRect(x: 0.20, y: 0.21, width: 0.10, height: 0.04), line: 0),
            WordBox(text: "abt", rect: NormalizedRect(x: 0.36, y: 0.20, width: 0.04, height: 0.04), line: 0),
            WordBox(text: "the", rect: NormalizedRect(x: 0.44, y: 0.19, width: 0.05, height: 0.04), line: 0),
            WordBox(text: "garden", rect: NormalizedRect(x: 0.51, y: 0.20, width: 0.10, height: 0.04), line: 0),
        ]
        let flags = [
            DoubtFlag(line: 0, tokens: 1..<2, reason: .unclear),
            DoubtFlag(line: 0, tokens: 2..<3, reason: .unclear),
            DoubtFlag(line: 0, tokens: 0..<0, reason: .unknownSignifier),
            DoubtFlag(line: 1, tokens: 1..<2, reason: .unclear),
        ]
        let located = await WordLocator(detector: FixedDetector(words: words)).boxes(for: flags, page: page, image: URL(filePath: "/nonexistent.jpg"))
        #expect(located.map { $0?.source } == [.vision, .interpolated, .lineBand, nil])
        #expect(close(located[0]?.rect, words[1].rect))
        // "about" fills the gap from Tomas (ends 0.30) to "the" (starts 0.44) but for the spaces either side: 5 of 7 characters.
        #expect(close(located[1]?.rect, NormalizedRect(x: 0.30 + 0.14 / 7, y: 0.19, width: 0.14 * 5 / 7, height: 0.06)))
        #expect(close(located[2]?.rect, NormalizedRect(x: 0, y: 0.19, width: 1, height: 0.06)))
    }

    /// Regression: two doubtful copies of the same word on a line both took the first copy's box.
    @Test func storedBoxesMatchRepeatedWordsInOrder() {
        let a = NormalizedRect(x: 0.1, y: 0.1, width: 0.05, height: 0.03), b = NormalizedRect(x: 0.5, y: 0.1, width: 0.05, height: 0.03)
        let mark = NormalizedRect(x: 0, y: 0.1, width: 1, height: 0.03)
        let stored = [WordBox(text: "the", rect: a, line: 0), WordBox(text: "the", rect: b, line: 0), WordBox(text: "", rect: mark, line: 0)]
        #expect(WordBox.matched([(0, ""), (0, "the"), (0, "the"), (1, "the")], in: stored) == [mark, a, b, nil])
        // Only one of two copies boxed: which one is unknown, so neither shows a box.
        #expect(WordBox.matched([(0, "the"), (0, "the")], in: [stored[1]]) == [nil, nil])
    }

    @Test func betweenNeedsBothNeighbours() {
        let line = ParsedPage(parsing: "Call Tomas about", profile: .default).lines[0]
        let r = NormalizedRect(x: 0.1, y: 0.1, width: 0.1, height: 0.04)
        #expect(WordBoxAlignment.between(2..<3, of: line, boxes: [r, r, nil]) == nil)
        #expect(WordBoxAlignment.between(0..<1, of: line, boxes: [nil, r, r]) == nil)
    }
}

struct InkLayoutTests {
    let rows = [[4, 3, 5], [2, 6], [5, 2, 3, 2]]

    /// The middle of each drawn row, in working pixels (the synthetic page is under the working edge, so unscaled).
    func drawnMiddles() -> [Int] { rows.indices.map { 100 + $0 * 80 + 18 } }

    @Test func bleedThroughIsNotInk() {
        let page = Synthetic.inkPage(rows, ghost: true)
        let found = InkLayout(image: page.image).rows()
        #expect(found.count == 3, "faint rows from the other side of the page are not rows")
        #expect(zip(found, drawnMiddles()).allSatisfy { ($0.top...$0.bottom).contains($1) })
        // A looser threshold would take the faint blocks between the rows for ink.
        let (w, h, level) = InkLayout.relativeLevel(page.image)
        let strict = InkLayout(image: page.image).ink, loose = level.map { $0 < 0.9 }
        let ghostBand = (150 * w)..<(165 * w)
        #expect(!strict[ghostBand].contains(true))
        #expect(loose[ghostBand].contains(true))
        #expect(h == 1200)
    }

    @Test func dotGridIsRemoved() {
        let page = Synthetic.inkPage(rows, dots: true)
        let layout = InkLayout(image: page.image)
        #expect(layout.rows().count == 3)
        // Below the writing there are only dots.
        #expect(!layout.ink[(500 * layout.width)...].contains(true))
    }

    @Test func rowsMapOnlyWhenCountsMatch() {
        func row(_ i: Int, top: Int? = nil) -> InkLayout.Row {
            let t = top ?? i * 40
            return .init(top: t, bottom: t + 30, peak: t + 15, left: 0, right: 10)
        }
        let five = (0..<5).map { row($0) }
        #expect(InkLayout.mapRows(lineCount: 5, rows: five, anchors: []) == [0, 1, 2, 3, 4])
        #expect(InkLayout.mapRows(lineCount: 4, rows: five, anchors: []) == [nil, nil, nil, nil])
        #expect(InkLayout.mapRows(lineCount: 5, rows: five, anchors: [(0, 0), (4, 4)]) == [0, 1, 2, 3, 4])
        // Four rows between two anchors three lines apart: that stretch, and the line below, stay unplaced.
        #expect(InkLayout.mapRows(lineCount: 5, rows: five, anchors: [(0, 0), (3, 4)]) == [0, nil, nil, 4, nil])
        // A row far below the writing (a page number) does not count against the lines above it.
        let withFooter = five + [row(5, top: 900)]
        #expect(InkLayout.mapRows(lineCount: 5, rows: withFooter, anchors: [(1, 1)]) == [0, 1, 2, 3, 4])
    }

    /// Regression: two lines merged into one tall row and a line wrapped onto two rows leave the count equal,
    /// so a count-only mapping put every line between them one row off.
    @Test func aTallRowStopsTheMapping() {
        let rows = [0, 40, 80, 160, 200].enumerated().map { i, top in
            InkLayout.Row(top: top, bottom: top + (i == 2 ? 70 : 30), peak: top + 15, left: 0, right: 10)
        }
        #expect(InkLayout.mapRows(lineCount: 5, rows: rows, anchors: []) == [nil, nil, nil, nil, nil])
        #expect(InkLayout.mapRows(lineCount: 5, rows: rows, anchors: [(0, 0), (4, 4)]) == [0, nil, nil, nil, 4])
        #expect(InkLayout.mapRows(lineCount: 5, rows: rows, anchors: [(3, 3)]) == [nil, nil, nil, 3, 4])
    }

    @Test func wordsSplitOnlyAtClearGaps() {
        let layout = InkLayout(image: Synthetic.inkPage(rows).image)
        let found = layout.rows()
        let split = try? #require(layout.words(in: found[2], count: 4))
        #expect(split?.map(\.lowerBound) == [80, 206, 278, 368])
        #expect(layout.words(in: found[2], count: 5) == nil, "a letter gap is no word gap")
        #expect(layout.words(in: found[2], count: 3) == nil, "a word gap left inside a word")

        // Gaps of 40 and 30 px: too close to tell which one ends the word.
        var ink = [Bool](repeating: false, count: 400 * 100)
        for x in [20..<60, 100..<140, 170..<210] { for y in 30..<66 { for i in x { ink[y * 400 + i] = true } } }
        let even = InkLayout(width: 400, height: 100, ink: ink)
        #expect(even.words(in: even.rows()[0], count: 2) == nil)
        #expect(even.words(in: even.rows()[0], count: 3)?.count == 3)
    }

    /// One row of solid ink blocks (y 30..<66) on a blank 400×100 mask.
    func blocks(_ xs: [Range<Int>]) -> InkLayout {
        var ink = [Bool](repeating: false, count: 400 * 100)
        for x in xs { for y in 30..<66 { for i in x { ink[y * 400 + i] = true } } }
        return InkLayout(width: 400, height: 100, ink: ink)
    }

    /// Regression: the bullet is dropped as a speck, so the split counting it cut "bravo" at a pen lift instead and
    /// every box moved one word left.
    @Test func aMissingBulletIsNotReplacedByAPenLift() throws {
        let layout = blocks([20..<100, 130..<170, 182..<212, 242..<330]) // alpha, bra|vo (12 px lift), charlie
        let page = ParsedPage(parsing: "· alpha bravo charlie", profile: .default)
        let line = try #require(layout.lines(page: page, visionBands: [nil], tokenBoxes: [[nil, nil, nil]])[0])
        #expect(line.tokens?.map { Int(($0.x * 400).rounded()) } == [20, 130, 242])
    }

    /// Regression: with no gap left inside a word to compare with, a pen lift passed as a word gap.
    @Test func aPenLiftIsNoWordGap() {
        #expect(blocks([20..<100, 108..<180]).words(in: blocks([20..<100, 108..<180]).rows()[0], count: 2) == nil)
        let spaced = blocks([20..<100, 120..<180])
        #expect(spaced.words(in: spaced.rows()[0], count: 2)?.map(\.lowerBound) == [20, 120])
    }

    /// Regression: a page crop catching the facing page's line ends beside the gutter joined them to this page's rows,
    /// and a word split counted a fragment as the first word.
    @Test func facingPageTextIsLeftOut() async throws {
        let page = Synthetic.inkPage(rows, facing: true)
        let layout = InkLayout(image: page.image)
        #expect(layout.rows().count == 3)
        #expect(layout.rows().allSatisfy { $0.left >= 140 })
        let url = try Synthetic.writeJPEG(page.image)
        defer { Synthetic.remove(url) }
        let transcript = ParsedPage(parsing: "Mend the fence\nCall Ines\nBook table for two", profile: .default)
        let flags = [DoubtFlag(line: 0, tokens: 0..<1, reason: .unclear), DoubtFlag(line: 2, tokens: 0..<1, reason: .unclear),
                     DoubtFlag(line: 1, tokens: 0..<0, reason: .unknownSignifier)]
        let located = await WordLocator(detector: WordBoxTests.FixedDetector(words: [])).boxes(for: flags, page: transcript, image: url)
        #expect(located.map { $0?.source } == [.ink, .ink, .lineBand])
        for (box, drawn) in zip(located, [page.words[0][0], page.words[2][0]]) {
            let r = try #require(box?.rect)
            #expect(abs(r.x * 900 - drawn.minX) <= 3 && abs((r.x + r.width) * 900 - drawn.maxX) <= 3, "\(r) vs \(drawn)")
        }
        #expect(abs((located[2]?.rect.x ?? 0) * 900 - 140) <= 3, "the band starts at this page's writing")
    }

    /// Regression: a word between two Vision-boxed neighbours got a gap split by character counts even when the ink
    /// showed exactly where it was.
    @Test func measuredInkBeatsCharacterCounts() async throws {
        let page = Synthetic.inkPage([[4, 3, 8]])
        let url = try Synthetic.writeJPEG(page.image)
        defer { Synthetic.remove(url) }
        func normalized(_ r: CGRect) -> NormalizedRect { NormalizedRect(x: r.minX / 900, y: r.minY / 1200, width: r.width / 900, height: r.height / 1200) }
        let vision = [WordBox(text: "Mend", rect: normalized(page.words[0][0]), line: 0), WordBox(text: "fence", rect: normalized(page.words[0][2]), line: 0)]
        let located = await WordLocator(detector: WordBoxTests.FixedDetector(words: vision))
            .boxes(for: [DoubtFlag(line: 0, tokens: 1..<2, reason: .unclear)], page: ParsedPage(parsing: "Mend the fence", profile: .default), image: url)
        let box = try #require(located[0])
        #expect(box.source == .ink)
        #expect(abs(box.rect.x * 900 - page.words[0][1].minX) <= 3 && abs((box.rect.x + box.rect.width) * 900 - page.words[0][1].maxX) <= 3)
    }

    @Test func noFacingPageNoCut() {
        let page = Synthetic.inkPage([[1, 3], [2, 2]])
        let layout = InkLayout(image: page.image)
        #expect(layout.rows().map(\.left) == [80, 80])
    }

    @Test func locatorBoxesWordsFromInkWhenVisionFindsNothing() async throws {
        let page = Synthetic.inkPage(rows, ghost: true, dots: true)
        let url = try Synthetic.writeJPEG(page.image)
        defer { Synthetic.remove(url) }
        let transcript = ParsedPage(parsing: "Mend the fence\nCall Ines\nBook table for two", profile: .default)
        let flags = [DoubtFlag(line: 0, tokens: 1..<2, reason: .unclear), DoubtFlag(line: 2, tokens: 3..<4, reason: .unclear)]
        let located = await WordLocator(detector: WordBoxTests.FixedDetector(words: [])).boxes(for: flags, page: transcript, image: url)
        #expect(located.map { $0?.source } == [.ink, .ink])
        for (box, drawn) in zip(located, [page.words[0][1], page.words[2][3]]) {
            let r = try #require(box?.rect)
            #expect(abs(r.x * 900 - drawn.minX) <= 3 && abs((r.x + r.width) * 900 - drawn.maxX) <= 3, "\(r) vs \(drawn)")
            #expect(r.y * 1200 <= drawn.minY + 2 && (r.y + r.height) * 1200 >= drawn.maxY - 2)
        }
        // One line too many in the transcript: the rows cannot be matched to its lines, so nothing is boxed.
        let longer = ParsedPage(parsing: "Mend the fence\nCall Ines\nBook table for two\nFeed the cat", profile: .default)
        #expect(await WordLocator(detector: WordBoxTests.FixedDetector(words: [])).boxes(for: flags, page: longer, image: url) == [nil, nil])
    }
}
