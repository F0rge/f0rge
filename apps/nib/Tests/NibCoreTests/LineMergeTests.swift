import Foundation
import NibCore
import Testing

/// Synthetic lines only.
@Suite struct LineMergeTests {
    let tokens = ["Call", "Mira", "about", "the", "kiln"]

    func span(_ r: Range<Int>, _ text: String, _ layer: LineSpan.Layer) -> LineSpan { LineSpan(tokens: r, text: text, layer: layer) }

    @Test func wordFixesLiveBesideOpenAndSettledDoubts() {
        // "Mira" is still open, "about" fixed by hand, "kiln" settled.
        let spans = [span(1..<2, "Mira", .open), span(2..<3, "abort", .fix), span(4..<5, "kilns", .settled)]
        #expect(LineMerge.parts(tokenCount: 5, spans: spans) == [.token(0), .span(0), .span(1), .token(3), .span(2)])
        #expect(LineMerge.text(tokens: tokens, spans: spans) == "Call Mira abort the kilns")
        // The doubt settled afterwards: both kept.
        var settled = spans
        settled[0] = span(1..<2, "Mara", .settled)
        #expect(LineMerge.text(tokens: tokens, spans: settled) == "Call Mara abort the kilns")
    }

    @Test func layersDecideOverlaps() {
        // A fix over a settled doubt's words wins; a doubt reopened (undo) under a fix shows until settled again.
        #expect(LineMerge.text(tokens: tokens, spans: [span(1..<3, "Mara about", .settled), span(1..<3, "Mara above", .fix)])
            == "Call Mara above the kiln")
        #expect(LineMerge.text(tokens: tokens, spans: [span(1..<2, "Mara", .fix), span(1..<2, "Mira", .open)]) == "Call Mira about the kiln")
    }

    @Test func insertionsKeepTheirPlace() {
        // A new word before "the", an open inserted word at the same place, and one after the last token.
        let spans = [span(3..<3, "all", .fix), span(3..<3, "of", .open), span(5..<5, "today", .fix)]
        #expect(LineMerge.text(tokens: tokens, spans: spans) == "Call Mira about all of the kiln today")
        // A fix made from a settled insertion's words replaces it; one strictly inside a shown span is hidden.
        #expect(LineMerge.text(tokens: tokens, spans: [span(3..<3, "al", .settled), span(3..<3, "all", .fix)]) == "Call Mira about all the kiln")
        #expect(LineMerge.text(tokens: tokens, spans: [span(1..<3, "Mara", .settled), span(2..<2, "x", .fix)]) == "Call Mara the kiln")
        // Out of range spans are clamped, never trap.
        #expect(LineMerge.text(tokens: tokens, spans: [span(4..<9, "kilns", .fix), span(9..<9, "now", .fix)]) == "Call Mira about the kilns now")
    }

    @Test func replacingAWordKeepsTheRestOfItsGroup() {
        let words = [LineMerge.Word("Call", tokens: 0..<1), .init("Mara", tokens: 1..<3), .init("above", tokens: 1..<3),
                     .init("the", tokens: 3..<4, editable: false)]
        #expect(LineMerge.replacing(0, with: "Tell", in: words)! == (0..<1, "Tell"))
        #expect(LineMerge.replacing(2, with: "about", in: words)! == (1..<3, "Mara about"))
        #expect(LineMerge.replacing(2, with: "", in: words)! == (1..<3, "Mara"), "a deleted word")
        #expect(LineMerge.replacing(0, with: "Call", in: words) == nil, "unchanged")
        #expect(LineMerge.replacing(3, with: "a", in: words) == nil, "an open doubt's word")
    }

    @Test func insertingFindsTheRightGroup() {
        let words = [LineMerge.Word("Call", tokens: 0..<1), .init("Mara", tokens: 1..<3), .init("about", tokens: 1..<3),
                     .init("all", tokens: 3..<3), .init("the", tokens: 3..<4, editable: false), .init("kiln", tokens: 4..<5)]
        #expect(LineMerge.inserting("x", before: 1, in: words)! == (1..<1, "x"), "between two plain groups")
        #expect(LineMerge.inserting("x", before: 2, in: words)! == (1..<3, "Mara x about"), "inside a group")
        #expect(LineMerge.inserting("x", before: 4, in: words)! == (3..<3, "all x"), "after an inserted word")
        #expect(LineMerge.inserting("x", before: 3, in: words)! == (3..<3, "x all"), "before an inserted word")
        #expect(LineMerge.inserting("x", before: 6, in: words)! == (5..<5, "x"), "at the end")
        #expect(LineMerge.inserting("x", before: 0, in: [])! == (0..<0, "x"), "an empty line")
        #expect(LineMerge.inserting("", before: 1, in: words) == nil)
    }

    @Test func reopeningRestoresSettledDoubtsAndWordFixes() {
        let page = PageID()
        func record(_ line: Int, _ r: Range<Int>, _ final: String, _ resolution: Resolution) -> CorrectionRecord {
            CorrectionRecord(pageID: page, line: line, tokens: r, mainReading: "", final: final, resolution: resolution)
        }
        let settle = record(0, 1..<2, "Mara", .typed)
        let fix = record(0, 2..<3, "abort", .typedUnflagged)
        let fixAgain = record(0, 2..<3, "above", .typedUnflagged)
        let cantRead = record(0, 4..<5, "[?]", .unreadable)
        let doubtCantRead = record(1, 0..<1, "[?]", .unreadable)
        let onSettled = record(0, 1..<2, "[?]", .unreadable)
        let lineEditDiff = record(2, 0..<1, "Tell", .typedUnflagged)
        let glossary = record(0, 3..<4, "a", .glossaryFix)
        let restored = LineMerge.restore([settle, fix, fixAgain, cantRead, doubtCantRead, onSettled, lineEditDiff, glossary],
                                         doubts: [(0, 1..<2), (1, 0..<1)], editedLines: [2])
        #expect(restored.settled == [0: settle, 1: doubtCantRead])
        #expect(restored.fixes == [fixAgain, cantRead, onSettled], "the latest fix per tokens; the edited line's diff is not a fix")
    }

    @Test func aFixStoresWhatTheMainReaderWrote() {
        let page = PageID(), box = NormalizedRect(x: 0.1, y: 0.2, width: 0.1, height: 0.02)
        let fix = LineMerge.correction(page: page, line: 3, tokens: 1..<3, read: tokens, final: "Mara above", box: box)
        #expect(fix.mainReading == "Mira about" && fix.final == "Mara above" && fix.resolution == .typedUnflagged && fix.wordBox == box)
        #expect(LineMerge.correction(page: page, line: 3, tokens: 2..<2, read: tokens, final: "all", box: nil).mainReading == "", "an insertion")
        #expect(LineMerge.correction(page: page, line: 3, tokens: 4..<5, read: tokens, final: "[?]", box: nil).resolution == .unreadable)
    }
}
