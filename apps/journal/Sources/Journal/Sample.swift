import AppKit
import CoreText
import Foundation
import ImageIO
import JournalCore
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

    static let importPages: [Page] = [
        Page(number: 15, truth: """
            16/11/2026
            · Sort the seed tins by month
            - Odile liked the Lantern cover
            x Mend the bird feeder
            """, main: "", second: nil),
        Page(number: 16, truth: """
            17/11/2026
            · Prune the apple tree
            x Pay the allotment fee
            - Rain all afternoon
            """, main: "", second: nil),
    ]

    static let readerTexts: [String: (main: String, second: String)] = [
        "incoming-1.png": (importPages[0].truth, importPages[0].truth.replacingOccurrences(of: "tins", with: "tens")),
        "incoming-2.png": (importPages[1].truth, importPages[1].truth.replacingOccurrences(of: "Prune", with: "Prone")),
    ]

    static let genericMain = """
        18/11/2026
        · Sweep the shed
        - Bruno lent me a ladder
        """
    static let genericSecond = """
        18/11/2026
        · Sweep the shed
        - Bruno sent me a ladder
        """

    static let glossary: [GlossaryEntry] = [
        GlossaryEntry(term: "Lantern", kind: .project, misreads: ["Lanteen"], mode: .fixSilently, note: "Side project"),
        GlossaryEntry(term: "Ines", kind: .person, misreads: ["Inas"]),
        GlossaryEntry(term: "KPR", kind: .acronym, misreads: ["KPA"]),
        GlossaryEntry(term: "11", kind: .quirk, misreads: ["17", "77"], note: "Month in date headings"),
    ]

    /// Fills the store and draws a placeholder photo per page; returns the word boxes per file.
    static func seed(_ store: some PageStore, library: URL) async throws -> [String: [WordBox]] {
        let profile = try await store.profile()
        var boxes: [String: [WordBox]] = [:]
        var ids: [Int: PageID] = [:]
        for page in pages {
            let file = "pages/page-\(page.number).png"
            boxes[(file as NSString).lastPathComponent] = try PlaceholderPage.render(page.truth, to: library.appendingPathComponent(file), seed: page.number)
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
        try await store.save(Comment(anchor: .day(JournalDate(year: 2026, month: 11, day: 4)), text: "Ask about the spare key.", createdAt: Date().addingTimeInterval(-86_400 * 3)))

        let reviewed = try await store.pages().filter { $0.status == .reviewed }.map {
            ReviewedPage(id: $0.id, type: $0.type, page: ParsedPage(parsing: $0.transcript ?? "", profile: profile))
        }
        try await store.replaceDays(JournalDocument.assemble(reviewed))
        return boxes
    }
}

/// Draws invented text in a handwriting font onto a dot-grid page and records each word's box,
/// standing in for a page photo and Vision until the real pipeline is wired.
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

/// Deterministic jitter so the placeholder pages look the same on every launch.
struct SeededRandom {
    private var state: UInt64
    init(seed: UInt64) { state = seed &* 6_364_136_223_846_793_005 &+ 1 }
    mutating func next(in range: ClosedRange<Double>) -> Double {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return range.lowerBound + Double(state >> 11) / Double(1 << 53) * (range.upperBound - range.lowerBound)
    }
}
