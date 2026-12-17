#if DEBUG
import AppKit
import CoreText
import Foundation
import ImageIO
import NibCore
import UniformTypeIdentifiers

/// Invented sample journal. Names, projects and text are fictional; no real journal content.
enum Sample {
    struct Page {
        var number: Int
        /// What the placeholder photo shows.
        var truth: String
        var main: String
        var second: String?
        var reviewed = false
    }

    static let pages: [Page] = [
        Page(number: 9, truth: """
            02/11/2026
            · Book the van for the allotment shed
            x Call Ines about the seed swap
            - Odile says the Lantern draft needs a cover
            > Fix the gate latch
            △ Slow morning, good run by the river
            """, main: "", reviewed: true),
        Page(number: 10, truth: """
            04/11/2026
            > Fix the gate latch
            x Send KPR notes to Bruno
            - Lantern cover sketch with Odile
            · Return library books
            05/11/2026
            x Book the van for the allotment shed
            - Ines lent me the bread book
            """, main: "", reviewed: true),
        Page(number: 11, truth: """
            08/11/2026
            · Fix the gate latch
            · Plan the Lantern launch
            x Return library books
            △ Felt clear headed after the walk
            """, main: "", reviewed: true),
        Page(number: 12, truth: """
            10/11/2026
            · Ask Odile to review the Lantern pitch
            x Pick up compost from Tomas
            - Bruno moved the KPR to Thursday
            · Order seeds for the spring beds
            11/11/2026
            > Fix the gate latch
            - Ines wants the bread book back
            △ Tired but the garden looks good
            """, main: """
            10/11/2026
            · Ask Odele to review the Lantern pitch
            x Pick up compost from Tomas
            - Bruno moved the KPR to Thursday
            · Order seeds for the spring beds
            11/11/2026
            > Fix the gate latch
            - Inas wants the bread book back
            △ Tired but the garden looks good
            """, second: """
            10/11/2026
            · Ask Odile to review the Lanteen pitch
            x Pick up compost from Thomas
            - Bruno moved the KPR to Thursday
            · Order seeds for the spring bids
            11/11/2026
            · Fix the gate latch
            - Inas wants the bread book back
            △ Tired but the garden[?] looks good
            """),
        Page(number: 13, truth: """
            12/11/2026
            · Draft the Lantern newsletter
            x Water the greenhouse
            ↳ Check the drip timer
            - Tomas offered his trailer for Saturday
            13/11/2026
            · Call the plumber about the outside tap
            △ Quiet evening reading
            """, main: """
            12/11/2026
            · Draft the Lanteen newsletter
            x Water the greenhouse
            ¿ Check the drip timer
            - Tomas offered his trailer for Saturday
            13/17/2026
            · Call the plumber about the outside tap
            △ Quiet evening reading
            """, second: """
            12/11/2026
            · Draft the Lantern newsletter
            x Water the greenhouse
            > Check the drip timer
            - Tomas offered his trailer for Saturday
            13/11/2026
            · Call the plumber about the outside tub
            △ Quiet evening reading
            """),
        // Second reader offline: only `[?]` and date rules apply.
        Page(number: 14, truth: """
            14/11/2026
            · Ask Bruno for the KPR slides
            - Seed swap at the hall on Sunday
            x Fix the gate latch
            """, main: """
            14/11/2026
            · Ask Bruno for the KPR slides[?]
            - Seed swap at the hall on Sunday
            x Fix the gate latch
            """),
    ]

    /// `-NibDemo import`'s incoming photos, in file-name order; the pair at 103 is drawn as one two-page spread.
    static let importPages: [Page] = [
        Page(number: 101, truth: """
            16/11/2026
            · Sort the seed tins by month
            - Odile liked the Lantern cover
            x Mend the bird feeder
            """, main: "", second: nil),
        Page(number: 102, truth: """
            17/11/2026
            · Prune the apple tree
            x Pay the allotment fee
            - Rain all afternoon
            """, main: "", second: nil),
        Page(number: 103, truth: """
            18/11/2026
            · Sweep the shed
            - Bruno lent me a ladder
            """, main: "", second: nil),
        Page(number: 103, truth: """
            19/11/2026
            x Repot the chillies
            · Label the jam jars
            """, main: "", second: nil),
        Page(number: 104, truth: """
            20/11/2026
            · Oil the garden bench
            - Tomas brought pears
            """, main: "", second: nil),
        Page(number: 105, truth: """
            21/11/2026
            x Clear the gutters
            △ Long walk, cold wind
            """, main: "", second: nil),
    ]

    /// A second notebook for `-NibDemo import`: two reviewed pages and one left unread by an earlier launch.
    static let pocketPages: [Page] = [
        Page(number: 1, truth: """
            03/11/2026
            · Measure the shed door
            - Ines found the spare hinge
            """, main: "", reviewed: true),
        Page(number: 2, truth: """
            06/11/2026
            x Buy wood glue
            · Sketch the bench repair
            """, main: "", reviewed: true),
        Page(number: 3, truth: """
            09/11/2026
            · Ask Tomas about the trailer
            """, main: ""),
    ]

    /// `-NibDemo sample`'s two photos, of a page on a desk with a shadow over it: imported at launch, they go through
    /// Prepare, whose rounds the demo's main reader scripts (`prepReply`).
    static let deskPages: [Page] = [
        Page(number: 15, truth: """
            15/11/2026
            · Plant the garlic
            - Odile sent the Lantern proofs
            x Return the trailer
            """, main: ""),
        Page(number: 16, truth: """
            16/11/2026
            · Order more twine
            △ Cold but bright
            """, main: ""),
    ]

    /// The demo main reader's reply to a Prepare round for the `conversation`-th page it prepares (from 1): every third
    /// page from the second asks for a retake; the others even the light, darken the ink, then are done.
    static func prepReply(conversation: Int, round: Int) -> String {
        let script = conversation % 3 == 2 ? [#"{"tool":"retake","why":"Finger over the page"}"#] : [
            #"{"tool":"even_light","strength":0.7,"why":"Shadow across the lower half"}"#,
            #"{"tool":"ink_contrast","amount":0.4,"why":"Faint strokes on the right"}"#,
            #"{"tool":"done","why":"Every line is legible"}"#,
        ]
        return script[min(max(round, 1), script.count) - 1]
    }

    static let genericMain = """
        18/11/2026
        · Sweep the shed
        - Bruno lent me a ladder
        x Pick up the seed order
        · Water the beans
        """
    static let genericSecond = """
        18/11/2026
        · Sweep the shad
        - Bruno sent me a ladder
        x Pick up the seed ordure
        · Water the beans
        """
    /// Invented summarized thinking, streamed by the demo's Claude while it reads.
    static let reasoning = """
        **Reading the page layout**

        The date sits in the top right corner, so this page starts a new day. Most lines begin with a dot, which marks \
        them as tasks.

        **Checking unclear words**

        One word on the third line is faint and could be "seed" or "seal"; the order mentioned earlier makes "seed" \
        likelier. The line with an x is a task already done.

        **Writing the transcript**

        Keeping every line in the order it was written.
        """

    static let glossary: [GlossaryEntry] = [
        GlossaryEntry(term: "Lantern", kind: .project, misreads: ["Lanteen"], mode: .fixSilently, note: "Side project"),
        GlossaryEntry(term: "Ines", kind: .person, misreads: ["Inas"]),
        GlossaryEntry(term: "KPR", kind: .acronym, misreads: ["KPA"]),
        GlossaryEntry(term: "11", kind: .quirk, misreads: ["17", "77"], note: "Month in date headings"),
    ]

    /// Fills the store and draws a placeholder photo per page; returns the word boxes per file.
    static func seed(_ store: some PageStore, location: LibraryLocation) async throws -> [String: [WordBox]] {
        let profile = try await store.profile()
        var boxes: [String: [WordBox]] = [:]
        var ids: [Int: PageID] = [:]
        for page in pages {
            let file = "Images/page-\(page.number).png"
            boxes[(file as NSString).lastPathComponent] = try PlaceholderPage.render(page.truth, to: location.folder.appending(path: file), seed: page.number)
            let record = PageRecord(order: page.number, imageFile: file, status: page.reviewed ? .reviewed : .toReview,
                                    transcript: page.reviewed ? ParsedPage(parsing: page.truth, profile: profile).text : nil,
                                    importedAt: Date().addingTimeInterval(-86_400 * Double(20 - page.number)))
            ids[page.number] = record.id
            try await store.save(record)
            if !page.reviewed {
                try await store.save(ReaderOutput(pageID: record.id, role: .main, readerName: "Claude", text: page.main))
                if let second = page.second {
                    try await store.save(ReaderOutput(pageID: record.id, role: .second, readerName: "Gemma", text: second))
                }
            }
        }
        for entry in glossary { try await store.save(entry) }

        // Two looked-at corrections of the same word make a glossary suggestion.
        let week: TimeInterval = -86_400 * 7
        for (n, token) in [(9, 0), (10, 4)] {
            try await store.save(CorrectionRecord(pageID: ids[n]!, line: 3, tokens: token..<token + 1, mainReading: "Odele", secondReading: "Odile",
                                                  final: "Odile", resolution: .choseSecond, timestamp: Date().addingTimeInterval(week)))
        }
        for n in [9, 10] {
            try await store.save(CorrectionRecord(pageID: ids[n]!, line: 2, tokens: 3..<4, mainReading: "Thomas", secondReading: "Tomas",
                                                  final: "Tomas", resolution: .typed, timestamp: Date().addingTimeInterval(week)))
        }

        try await store.save(Comment(anchor: .line(page: ids[12]!, line: 3), text: "Check the new room booking.", createdAt: Date().addingTimeInterval(-86_400 * 2)))
        try await store.save(Comment(anchor: .day(JournalDate(year: 2026, month: 11, day: 4), notebookID: Notebook.defaultID), text: "Ask about the spare key.", createdAt: Date().addingTimeInterval(-86_400 * 3)))

        try await store.replaceDays(JournalDocument.days(from: store.pages(), profile: profile))
        return boxes
    }
}

extension Sample {
    /// `-NibDemo sample`'s launch import: the desk photos, in file-name order.
    static func deskPhotos(location: LibraryLocation) throws -> [URL] {
        try deskPages.map { page in
            let url = location.folder.appending(path: "IMG_0\(page.number).png")
            try PlaceholderPage.renderOnDesk(page.truth, to: url, seed: page.number)
            return url
        }
    }

    /// `-NibDemo import`: a second notebook with its own pages, then the incoming photos (one spread, one broken
    /// file), returned in the order they are dropped.
    static func seedImport(_ store: some PageStore, location: LibraryLocation) async throws -> [URL] {
        let profile = try await store.profile()
        let pocket = try await store.createNotebook(name: "Pocket Notebook")
        let first = (try await store.pages().map(\.order).max() ?? 0) + 1
        for (i, page) in pocketPages.enumerated() {
            let file = "Images/pocket-\(page.number).png"
            _ = try PlaceholderPage.render(page.truth, to: location.folder.appending(path: file), seed: 70 + i)
            try await store.save(PageRecord(notebookID: pocket.id, order: first + i, imageFile: file, status: page.reviewed ? .reviewed : .queued,
                                            transcript: page.reviewed ? ParsedPage(parsing: page.truth, profile: profile).text : nil))
        }
        try await store.replaceDays(JournalDocument.days(from: store.pages(), profile: profile))

        var urls: [URL] = []
        for number in Array(Set(importPages.map(\.number))).sorted() {
            let url = location.folder.appending(path: "IMG_0\(number).png")
            let truths = importPages.filter { $0.number == number }.map(\.truth)
            if truths.count == 2 {
                try PlaceholderPage.renderSpread(truths[0], truths[1], to: url, seed: number)
            } else {
                _ = try PlaceholderPage.render(truths[0], to: url, seed: number)
            }
            urls.append(url)
        }
        let broken = location.folder.appending(path: "IMG_0106.jpg")
        try Data("not a photo".utf8).write(to: broken)
        return urls + [broken]
    }
}

/// Draws invented text in a handwriting font onto a dot-grid page and records each word's box,
/// standing in for a page photo and the word-box locator.
enum PlaceholderPage {
    static let size = CGSize(width: 1000, height: 1500)

    static func render(_ text: String, to url: URL, seed: Int) throws -> [WordBox] {
        let w = Int(size.width), h = Int(size.height)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw CocoaError(.fileWriteUnknown) }

        ctx.setFillColor(CGColor(srgbRed: 0.985, green: 0.972, blue: 0.94, alpha: 1))
        ctx.fill(CGRect(origin: .zero, size: size))
        ctx.setFillColor(CGColor(srgbRed: 0.78, green: 0.77, blue: 0.74, alpha: 1))
        for x in stride(from: 40, to: w, by: 40) {
            for y in stride(from: 40, to: h, by: 40) { ctx.fillEllipse(in: CGRect(x: Double(x) - 1, y: Double(y) - 1, width: 2.4, height: 2.4)) }
        }

        let font = CTFontCreateWithName("BradleyHandITCTT-Bold" as CFString, 38, nil)
        let headingFont = CTFontCreateWithName("BradleyHandITCTT-Bold" as CFString, 44, nil)
        let ink = CGColor(srgbRed: 0.11, green: 0.16, blue: 0.3, alpha: 1)
        var rng = SeededRandom(seed: UInt64(seed))
        var boxes: [WordBox] = []
        var y = 150.0  // from the top

        for (lineIndex, line) in text.split(separator: "\n").map(String.init).enumerated() {
            let isHeading = line.first?.isNumber == true
            if isHeading, lineIndex > 0 { y += 30 }
            var x = isHeading ? 90.0 : 80.0 + rng.next(in: -6...6)
            let baseline = y + rng.next(in: -4...4)
            for word in line.split(separator: " ") {
                let attributed = NSAttributedString(string: String(word), attributes: [
                    NSAttributedString.Key(kCTFontAttributeName as String): isHeading ? headingFont : font,
                    NSAttributedString.Key(kCTForegroundColorAttributeName as String): ink,
                ])
                let ctLine = CTLineCreateWithAttributedString(attributed)
                var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
                let width = CTLineGetTypographicBounds(ctLine, &ascent, &descent, &leading)
                let wordBaseline = baseline + rng.next(in: -2...2)
                ctx.textPosition = CGPoint(x: x, y: size.height - wordBaseline)
                CTLineDraw(ctLine, ctx)
                let top = wordBaseline - ascent * 0.8
                boxes.append(WordBox(text: String(word), rect: NormalizedRect(
                    x: (x - 4) / size.width, y: (top - 4) / size.height,
                    width: (width + 8) / size.width, height: (ascent * 0.8 + descent + 8) / size.height), line: lineIndex))
                x += width + 14 + rng.next(in: 0...6)
            }
            y += isHeading ? 78 : 70
        }

        guard let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw CocoaError(.fileWriteUnknown) }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else { throw CocoaError(.fileWriteUnknown) }
        return boxes
    }
}

extension PlaceholderPage {
    /// Two placeholder pages side by side with a shaded gutter, like a photo of an open notebook.
    static func renderSpread(_ left: String, _ right: String, to url: URL, seed: Int) throws {
        let dir = FileManager.default.temporaryDirectory.appending(path: "nib-spread-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let halves = try [left, right].enumerated().map { i, text in
            let file = dir.appending(path: "\(i).png")
            _ = try render(text, to: file, seed: seed + i)
            return try PageImaging.load(file)
        }
        let w = Int(size.width) * 2, h = Int(size.height)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw CocoaError(.fileWriteUnknown) }
        for (i, half) in halves.enumerated() { ctx.draw(half, in: CGRect(x: Double(i) * size.width, y: 0, width: size.width, height: size.height)) }
        // The gutter's shadow, darkest in the middle, where the split goes.
        for dx in -24...24 {
            ctx.setFillColor(CGColor(gray: 0, alpha: 0.35 * (1 - Double(abs(dx)) / 25)))
            ctx.fill(CGRect(x: size.width + Double(dx), y: 0, width: 1, height: size.height))
        }
        guard let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw CocoaError(.fileWriteUnknown) }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else { throw CocoaError(.fileWriteUnknown) }
    }
}

extension PlaceholderPage {
    /// A placeholder page lying slightly turned on a dark desk, a shadow over its lower half: something for the page
    /// outline and the light to fix.
    static func renderOnDesk(_ text: String, to url: URL, seed: Int) throws {
        let dir = FileManager.default.temporaryDirectory.appending(path: "nib-desk-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        _ = try render(text, to: dir.appending(path: "page.png"), seed: seed)
        let page = try PageImaging.load(dir.appending(path: "page.png"))
        let w = Int(size.width * 1.3), h = Int(size.height * 1.2)
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let shadow = CGGradient(colorsSpace: space, colors: [CGColor(gray: 0, alpha: 0.35), CGColor(gray: 0, alpha: 0)] as CFArray, locations: [0, 1])
        else { throw CocoaError(.fileWriteUnknown) }
        ctx.setFillColor(CGColor(srgbRed: 0.24, green: 0.19, blue: 0.15, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.translateBy(x: Double(w) / 2, y: Double(h) / 2)
        ctx.rotate(by: 0.035)
        let rect = CGRect(x: -size.width / 2, y: -size.height / 2, width: size.width, height: size.height)
        ctx.draw(page, in: rect)
        ctx.clip(to: rect)
        ctx.drawLinearGradient(shadow, start: CGPoint(x: 0, y: rect.minY), end: CGPoint(x: 0, y: rect.midY), options: [])
        guard let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw CocoaError(.fileWriteUnknown) }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else { throw CocoaError(.fileWriteUnknown) }
    }
}

/// Deterministic jitter so the placeholder pages look the same on every launch.
struct SeededRandom {
    private var state: UInt64
    init(seed: UInt64) { state = seed &* 6_364_136_223_846_793_005 &+ 1 }
    mutating func next(in range: ClosedRange<Double>) -> Double {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return range.lowerBound + Double(state >> 11) / Double(1 << 53) * (range.upperBound - range.lowerBound)
    }
}
#endif
