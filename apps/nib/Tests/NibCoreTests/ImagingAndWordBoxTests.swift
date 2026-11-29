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
    /// Regression: two doubtful copies of the same word on a line both took the first copy's box.
    @Test func storedBoxesMatchRepeatedWordsInOrder() {
        let a = NormalizedRect(x: 0.1, y: 0.1, width: 0.05, height: 0.03), b = NormalizedRect(x: 0.5, y: 0.1, width: 0.05, height: 0.03)
        let mark = NormalizedRect(x: 0, y: 0.1, width: 1, height: 0.03)
        let stored = [WordBox(text: "the", rect: a, line: 0), WordBox(text: "the", rect: b, line: 0), WordBox(text: "", rect: mark, line: 0)]
        #expect(WordBox.matched([(0, ""), (0, "the"), (0, "the"), (1, "the")], in: stored) == [mark, a, b, nil])
        // Only one of two copies boxed: which one is unknown, so neither shows a box.
        #expect(WordBox.matched([(0, "the"), (0, "the")], in: [stored[1]]) == [nil, nil])
    }
}
