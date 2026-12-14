import CoreGraphics
import Foundation
import os
import Testing
@testable import NibCore

/// Synthetic pages only: drawn quads, gradients and strokes.
struct PrepImagingTests {
    /// sRGB bytes of the whole image, read once; `rgb(x, y)` has a top-left origin.
    struct Pixels {
        let w: Int, h: Int, bytes: [UInt8]
        init(_ image: CGImage) {
            w = image.width
            h = image.height
            let ctx = Synthetic.canvas(w, h)
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            let data = ctx.data!.assumingMemoryBound(to: UInt8.self)
            bytes = Array(UnsafeBufferPointer(start: data, count: ctx.bytesPerRow * h))
            rowBytes = ctx.bytesPerRow
        }
        private let rowBytes: Int
        func rgb(_ x: Int, _ y: Int) -> (r: Int, g: Int, b: Int) {
            let i = y * rowBytes + x * 4
            return (Int(bytes[i]), Int(bytes[i + 1]), Int(bytes[i + 2]))
        }
        func grey(_ x: Int, _ y: Int) -> Int { let p = rgb(x, y); return (p.r + p.g + p.b) / 3 }
        /// At a fraction of the size.
        func grey(_ fx: Double, _ fy: Double) -> Int { grey(min(w - 1, Int(fx * Double(w))), min(h - 1, Int(fy * Double(h)))) }
    }

    static let tilted = Quad(topLeft: .init(x: 0.2, y: 0.15), topRight: .init(x: 0.8, y: 0.1),
                             bottomRight: .init(x: 0.85, y: 0.9), bottomLeft: .init(x: 0.15, y: 0.85))

    /// A light page on a dark desk; with `marker`, a black dot 10% in from the page's top-left corner.
    static func desk(_ q: Quad, width: Int = 800, height: Int = 1000, marker: Bool = false, text: Bool = false) -> CGImage {
        let ctx = Synthetic.canvas(width, height, fill: CGColor(srgbRed: 0.2, green: 0.16, blue: 0.12, alpha: 1))
        let p = { (n: NormalizedPoint) in CGPoint(x: n.x * Double(width), y: (1 - n.y) * Double(height)) }
        ctx.setFillColor(CGColor(srgbRed: 0.97, green: 0.95, blue: 0.92, alpha: 1))
        ctx.addLines(between: q.points.map(p))
        ctx.closePath()
        ctx.fillPath()
        if marker {
            let m = NormalizedPoint(x: q.topLeft.x + 0.1 * (q.topRight.x - q.topLeft.x) + 0.1 * (q.bottomLeft.x - q.topLeft.x),
                                    y: q.topLeft.y + 0.1 * (q.topRight.y - q.topLeft.y) + 0.1 * (q.bottomLeft.y - q.topLeft.y))
            ctx.setFillColor(CGColor(gray: 0, alpha: 1))
            ctx.fillEllipse(in: CGRect(x: p(m).x - 20, y: p(m).y - 20, width: 40, height: 40))
        }
        if text {
            ctx.setFillColor(CGColor(gray: 0.1, alpha: 1))
            for i in 0..<12 { ctx.fill(CGRect(x: 0.3 * Double(width), y: (0.75 - 0.045 * Double(i)) * Double(height), width: 0.4 * Double(width), height: 8)) }
        }
        return ctx.makeImage()!
    }

    @Test func cornersStraightenThePageToFillTheFrame() {
        let out = Pixels(PrepImaging.render(Self.desk(Self.tilted, marker: true), [PrepStep(.corners(Self.tilted))]))
        for (x, y) in [(0.03, 0.03), (0.97, 0.03), (0.97, 0.97), (0.03, 0.97), (0.5, 0.5)] {
            #expect(out.grey(x, y) > 200, "paper at (\(x), \(y)), no desk left")
        }
        #expect(out.grey(0.1, 0.1) < 60, "the dot 10% in from the page's top-left lands 10% in from the output's")
        #expect(out.grey(0.9, 0.1) > 200 && out.grey(0.1, 0.9) > 200, "not mirrored")
    }

    @Test func evenLightFlattensAGradientAndKeepsInkDark() {
        let w = 1200, h = 900
        let ctx = Synthetic.canvas(w, h)
        let gradient = CGGradient(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
                                  colorComponents: [0.45, 0.36, 0.32, 1, 0.98, 0.93, 0.88, 1], locations: [0, 1], count: 2)!
        ctx.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: w, y: 0), options: [])
        ctx.setFillColor(CGColor(gray: 0, alpha: 1))
        for y in stride(from: 150, to: 900, by: 150) { ctx.fill(CGRect(x: 60, y: y, width: 1080, height: 6)) } // strokes
        let page = ctx.makeImage()!
        let before = Pixels(page), after = Pixels(PrepImaging.render(page, [PrepStep(.evenLight(1))]))
        let paper = [30, 300, 600, 900, 1170].map { (x: $0, y: 75) } // between strokes (y top-left)
        func spread(_ p: Pixels) -> Int { let g = paper.map { p.grey($0.x, $0.y) }; return g.max()! - g.min()! }
        #expect(spread(before) > 100)
        #expect(spread(after) < spread(before) / 5, "paper evened: \(spread(before)) → \(spread(after))")
        #expect(paper.allSatisfy { after.grey($0.x, $0.y) > 215 }, "paper near-white")
        let ink = [100, 600, 1100].map { after.grey($0, h - 153) }
        #expect(ink.allSatisfy { $0 < 60 }, "strokes stay dark: \(ink)")
        let warm = after.rgb(600, 75)
        #expect(abs(warm.r - warm.b) < 8, "cast removed: \(warm)")
        let half = Pixels(PrepImaging.render(page, [PrepStep(.evenLight(0.5))])).rgb(600, 75), cast = before.rgb(600, 75)
        #expect(abs(half.r - half.b) * 3 < abs(cast.r - cast.b), "half strength: mixed halfway, then half desaturated")
    }

    /// 200×100 white with a red square at the top-left.
    static func marked() -> CGImage {
        let ctx = Synthetic.canvas(200, 100)
        ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 80, width: 20, height: 20))
        return ctx.makeImage()!
    }

    @Test func stepsFoldIntoOneSettingPerTool() {
        let q = Self.tilted
        let s = PrepSettings([PrepStep(.rotate(quarterTurns: 1)), PrepStep(.corners(q)), PrepStep(.evenLight(0.3)),
                              PrepStep(.evenLight(1.4)), PrepStep(.sharpen(-1)), PrepStep(.inkContrast(0.2)),
                              PrepStep(.rotate(quarterTurns: 6))])
        #expect(s.quarterTurns == 2 && s.corners == nil, "a later rotate replaces and clears the outline")
        #expect(s.evenLight == 1 && s.sharpen == 0 && s.inkContrast == 0.2)
        #expect(PrepSettings([PrepStep(.rotate(quarterTurns: -1)), PrepStep(.corners(q))]).corners == q)
        #expect(PrepSettings([PrepStep(.rotate(quarterTurns: -1))]).quarterTurns == 3)
    }

    @Test func rotateRendersBeforeCorners() {
        let quadrant = Quad(topLeft: .init(x: 0.5, y: 0), topRight: .init(x: 1, y: 0),
                            bottomRight: .init(x: 1, y: 0.5), bottomLeft: .init(x: 0.5, y: 0.5))
        // Turned clockwise the page is 100×200 with the red square top-right; its top-right quadrant holds it.
        let out = PrepImaging.render(Self.marked(), [PrepStep(.rotate(quarterTurns: 1)), PrepStep(.corners(quadrant))])
        #expect((out.width, out.height) == (50, 100))
        let p = Pixels(out)
        #expect(p.rgb(45, 8).r > 200 && p.rgb(45, 8).g < 60, "red square top-right")
        #expect(p.grey(5, 90) > 230)
        // A rotate after the outline clears it: the whole turned crop.
        let cleared = PrepImaging.render(Self.marked(), [PrepStep(.corners(quadrant)), PrepStep(.rotate(quarterTurns: 1))])
        #expect((cleared.width, cleared.height) == (100, 200))
    }

    @Test func renderCapsTheLongEdgeAndThumbnailsAreSmall() {
        let big = Synthetic.canvas(4000, 3000).makeImage()!
        let full = PrepImaging.render(big, [PrepStep(.evenLight(0.5)), PrepStep(.sharpen(0.3))])
        #expect(max(full.width, full.height) == 3000 && full.width == 3000 && full.height == 2250)
        let steps = [PrepStep(.corners(Self.tilted)), PrepStep(.inkContrast(0.4))]
        let thumb = PrepImaging.render(big, steps.prefix(1), maxEdge: 200)
        #expect(max(thumb.width, thumb.height) <= 200 && max(thumb.width, thumb.height) >= 190)
    }

    @Test func outlinedDrawsTheQuadOnACopy() {
        let blank = Synthetic.canvas(400, 500).makeImage()!
        let q = Quad(topLeft: .init(x: 0.2, y: 0.2), topRight: .init(x: 0.8, y: 0.2),
                     bottomRight: .init(x: 0.8, y: 0.8), bottomLeft: .init(x: 0.2, y: 0.8))
        let drawn = PrepImaging.outlined(blank, q)
        #expect((drawn.width, drawn.height) == (400, 500))
        let edge = Pixels(drawn).rgb(200, 100) // middle of the top edge (y = 0.2 × 500)
        #expect(edge.r > 200 && edge.g < 80, "magenta outline")
        #expect(Pixels(drawn).grey(200, 250) > 250, "inside untouched")
        #expect(Pixels(PrepImaging.outlined(blank, nil)).grey(200, 250) > 250)
    }

    @Test(.enabled(if: !skipRealVision)) func outlineFindsAPageOnADesk() throws {
        let found = try #require(PrepImaging.outline(Self.desk(Self.tilted, text: true)))
        for (a, b) in zip(found.points, Self.tilted.points) {
            #expect(abs(a.x - b.x) < 0.03 && abs(a.y - b.y) < 0.03, "\(a) vs \(b)")
        }
        #expect(PrepImaging.outline(Synthetic.canvas(600, 800, fill: CGColor(gray: 0.95, alpha: 1)).makeImage()!) == nil,
                "blank paper: no page to cut")
        let auto = Preparer.automaticSteps(Self.desk(Self.tilted, text: true))
        #expect(auto.count == 1 && auto[0].why == nil)
    }

    @Test func quadOrderAreaAndPlausibility() {
        let ccw = Quad(any: [.init(x: 0.1, y: 0.1), .init(x: 0.1, y: 0.9), .init(x: 0.9, y: 0.9), .init(x: 0.9, y: 0.1)])
        #expect(ccw.topLeft == .init(x: 0.1, y: 0.1) && ccw.topRight == .init(x: 0.9, y: 0.1))
        #expect(ccw.bottomRight == .init(x: 0.9, y: 0.9) && ccw.bottomLeft == .init(x: 0.1, y: 0.9))
        #expect(abs(ccw.area - 0.64) < 1e-9 && ccw.isPlausiblePage)
        let dented = Quad(topLeft: .init(x: 0.1, y: 0.1), topRight: .init(x: 0.9, y: 0.1),
                          bottomRight: .init(x: 0.5, y: 0.2), bottomLeft: .init(x: 0.1, y: 0.9))
        #expect(!dented.isConvex)
        let small = Quad(any: [.init(x: 0.4, y: 0.4), .init(x: 0.6, y: 0.4), .init(x: 0.6, y: 0.6), .init(x: 0.4, y: 0.6)])
        #expect(!small.isPlausiblePage)
    }
}

struct PrepReplyTests {
    @Test func parsesFencedAndProseWrappedReplies() {
        let fenced = "```json\n{\"tool\":\"even_light\",\"strength\":0.6,\"why\":\"shadow on the left\"}\n```"
        #expect(PrepReply.parse(fenced) == .step(PrepStep(.evenLight(0.6), why: "shadow on the left")))
        let prose = #"The page is sideways. {"tool":"rotate","quarter_turns":5,"why":"page lies sideways"} Hope that helps."#
        #expect(PrepReply.parse(prose) == .step(PrepStep(.rotate(quarterTurns: 1), why: "page lies sideways")))
        #expect(PrepReply.parse(#"{"tool":"done","why":"every line {clear}"}"#) == .end(.done("every line {clear}")))
        #expect(PrepReply.parse(#"{"note":1} then {"tool":"retake","why":"thumb over lines"}"#) == .end(.retake("thumb over lines")))
        #expect(PrepReply.parse(#"{"tool":"sharpen","amount":1.7}"#) == .step(PrepStep(.sharpen(1), why: "")), "clamped, why optional")
        #expect(PrepReply.parse(#"{"tool":"rotate","quarter_turns":-1,"why":"x"}"#) == .step(PrepStep(.rotate(quarterTurns: 3), why: "x")))
    }

    @Test func cornersAreReorderedClampedAndChecked() {
        let ccw = #"{"tool":"set_corners","corners":[[0.05,0.04],[-0.01,0.97],[0.96,1.01],[0.95,0.03]],"why":"desk at edges"}"#
        guard case .step(let step) = PrepReply.parse(ccw), case .corners(let q) = step.tool else {
            Issue.record("not parsed")
            return
        }
        #expect(q.topLeft == .init(x: 0.05, y: 0.04) && q.topRight == .init(x: 0.95, y: 0.03))
        #expect(q.bottomRight == .init(x: 0.96, y: 1) && q.bottomLeft == .init(x: 0, y: 0.97))
    }

    @Test func rejectsInvalidActions() {
        let invalid = [
            #"{"tool":"set_corners","corners":[[0.1,0.1],[1.2,0.1],[0.9,0.9],[0.1,0.9]]}"#, // outside the image
            #"{"tool":"set_corners","corners":[[0.1,0.1],[0.9,0.1],[0.5,0.2],[0.1,0.9]]}"#, // dented
            #"{"tool":"set_corners","corners":[[0.4,0.4],[0.6,0.4],[0.6,0.6],[0.4,0.6]]}"#, // too small for a page
            #"{"tool":"set_corners","corners":[[0.1,0.1],[0.9,0.1],[0.9,0.9]]}"#,
            #"{"tool":"rotate","quarter_turns":4}"#,
            #"{"tool":"rotate","quarter_turns":1.5}"#,
            #"{"tool":"even_light","strength":"high"}"#,
            #"{"tool":"flatten_curve","amount":0.5}"#,
            "The page looks fine to me.",
            "",
        ]
        for text in invalid { #expect(PrepReply.parse(text) == nil, "\(text)") }
    }

    @Test func promptListsTheRoundsSoFar() {
        let q = PrepImagingTests.tilted
        let prompt = PrepPrompt.build(steps: [PrepStep(.corners(q)), PrepStep(.rotate(quarterTurns: 1), why: "sideways"),
                                              PrepStep(.rotate(quarterTurns: 3), why: "still sideways")], round: 3, of: 6)
        #expect(prompt.contains(#"1. {"tool":"set_corners","corners":[[0.2,0.15],[0.8,0.1],[0.85,0.9],[0.15,0.85]]} (automatic)"#))
        #expect(prompt.contains(#"2. {"tool":"rotate","quarter_turns":1} why: sideways"#))
        #expect(prompt.contains(#"3. {"tool":"rotate","quarter_turns":2} why: still sideways"#), "turns from the page before")
        #expect(prompt.contains("round 3 of at most 6"))
        #expect(PrepPrompt.build(steps: [], round: 1, of: 6).contains("Rounds so far:\nnone"))
    }
}

struct PreparerTests {
    enum Reply: Sendable { case text(String), unavailable, failure, cancel(String) }

    /// Answers from a script (the last answer repeats) and records each call's prompt and images.
    final class ScriptedReader: Reader {
        let name = "Scripted"
        let script: [Reply]
        let calls = OSAllocatedUnfairLock(initialState: [(prompt: String, page: CGSize, reference: CGSize?)]())
        init(_ script: [Reply]) { self.script = script }

        func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
            let page = try PageImaging.load(image)
            let reference = try attachments.first.map { try PageImaging.load($0) }
            let n = calls.withLock {
                $0.append((prompt, CGSize(width: page.width, height: page.height), reference.map { CGSize(width: $0.width, height: $0.height) }))
                return $0.count - 1
            }
            #expect(attachments.count == 1)
            switch script[min(n, script.count - 1)] {
            case .text(let t): return t
            case .unavailable: throw ReaderError.unavailable("signed out")
            case .failure: throw ReaderFailure("exited 1")
            case .cancel(let t):
                withUnsafeCurrentTask { $0?.cancel() }
                return t
            }
        }
    }

    static let crop = Synthetic.page(["Water the plants", "Call Avery"], width: 300, height: 400, fontSize: 24)
    let outline = [PrepStep(.corners(PrepImagingTests.tilted))]

    static func run(_ script: [Reply], start: [PrepStep]? = nil, maxRounds: Int = 6) async throws
        -> (steps: [PrepStep], outcome: PrepOutcome?, rounds: [Int], reader: ScriptedReader) {
        let reader = ScriptedReader(script)
        let seen = OSAllocatedUnfairLock(initialState: [Int]())
        let r = try await Preparer(reader: reader, maxRounds: maxRounds).rounds(crop: crop, steps: start ?? [PrepStep(.corners(PrepImagingTests.tilted))]) { round, _ in
            seen.withLock { $0.append(round) }
        }
        return (r.steps, r.outcome, seen.withLock { $0 }, reader)
    }

    @Test func stepsUntilDone() async throws {
        let r = try await Self.run([.text(#"{"tool":"even_light","strength":0.5,"why":"shadow lower right"}"#),
                               .text(#"Sure: {"tool":"rotate","quarter_turns":2,"why":"upside down"}"#),
                               .text(#"{"tool":"done","why":"all lines legible"}"#)])
        #expect(r.steps == outline + [PrepStep(.evenLight(0.5), why: "shadow lower right"),
                                      PrepStep(.rotate(quarterTurns: 2), why: "upside down")])
        #expect(r.outcome == .done("all lines legible"))
        #expect(r.rounds == [1, 2, 3])
        #expect(PagePrep(file: "x.jpg", steps: r.steps, outcome: r.outcome).rounds == 3)
        let calls = r.reader.calls.withLock { $0 }
        #expect(calls.count == 3)
        #expect(calls[0].reference == CGSize(width: 300, height: 400), "the crop with its outline")
        #expect(calls[0].page.width < 300, "the page as cut by the outline")
        #expect(calls[2].reference == CGSize(width: 300, height: 400), "turned twice: same size")
        #expect(calls[1].prompt.contains(#"2. {"tool":"even_light","strength":0.5} why: shadow lower right"#))
        #expect(calls[2].prompt.contains("round 3 of at most 6"))
    }

    @Test func rotateIsFromHowThePageLooksNow() async throws {
        let r = try await Self.run([.text(#"{"tool":"rotate","quarter_turns":2,"why":"upside down"}"#), .text(#"{"tool":"done","why":"ok"}"#)],
                              start: [PrepStep(.rotate(quarterTurns: 1))])
        #expect(r.steps.last == PrepStep(.rotate(quarterTurns: 3), why: "upside down"))
        #expect(r.reader.calls.withLock { $0[0].reference } == CGSize(width: 400, height: 300))
    }

    @Test func retakeEndsAtOnce() async throws {
        let r = try await Self.run([.text(#"{"tool":"retake","why":"finger over the lines"}"#)])
        #expect(r.steps == outline && r.outcome == .retake("finger over the lines") && r.rounds == [1])
    }

    @Test func capStopsWithoutAnOutcome() async throws {
        let r = try await Self.run([.text(#"{"tool":"sharpen","amount":0.2,"why":"soft"}"#)], maxRounds: 3)
        #expect(r.steps.count == 4 && r.outcome == nil)
        #expect(r.reader.calls.withLock { $0.count } == 3)
    }

    @Test func unparseableOrFailedReadKeepsTheStepsSoFar() async throws {
        let r = try await Self.run([.text(#"{"tool":"ink_contrast","amount":0.2,"why":"faint pencil"}"#), .text("I cannot help with that.")])
        #expect(r.steps == outline + [PrepStep(.inkContrast(0.2), why: "faint pencil")] && r.outcome == nil)
        #expect(r.rounds == [1])
        let failed = try await Self.run([.text(#"{"tool":"sharpen","amount":0.2,"why":"soft"}"#), .failure])
        #expect(failed.steps.count == 2 && failed.outcome == nil)
    }

    @Test func unavailablePropagates() async {
        await #expect(throws: ReaderError.unavailable("signed out")) { _ = try await Self.run([.unavailable]) }
    }

    @Test func cancellationStopsBetweenRounds() async {
        // The reader cancels the task it runs in: a child task, so the test's own task is not cancelled.
        let task = Task { _ = try await Self.run([.cancel(#"{"tool":"sharpen","amount":0.2,"why":"soft"}"#)]) }
        await #expect(throws: CancellationError.self) { try await task.value }
    }
}
