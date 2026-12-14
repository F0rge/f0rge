import Foundation
import NibCore
import Testing

/// Synthetic lines only.
@Suite struct LineMergeTests {
    let tokens = ["Call", "Mira", "about", "the", "kiln"]

    func span(_ r: Range<Int>, _ text: String, _ layer: LineSpan.Layer) -> LineSpan { LineSpan(tokens: r, text: text, layer: layer) }

    @Test func typedWordIsOneLine() {
        #expect(LineMerge.typed("review\nx") == "review x")
        #expect(LineMerge.typed("  Mira \r\n\t about\u{2028} ") == "Mira about")
        #expect(LineMerge.typed("\n \n") == "")
        #expect(LineMerge.typed("kiln") == "kiln")
    }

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
        #expect(LineMerge.text(tokens: tokens, spans: spans) == "Call Mira about of all the kiln today", "a doubt's insertion before a fix's")
        // One strictly inside a shown span is hidden.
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

    @Test func aWordInsertedNextToAnInsertedDoubtSurvivesAcceptingIt() {
        let line = ["about", "the", "kiln"]
        // "very" is an open inserted-word doubt before "the"; you insert "much" in the gap after it.
        let words = [LineMerge.Word("about", tokens: 0..<1), .init("very", tokens: 1..<1, editable: false),
                     .init("the", tokens: 1..<2), .init("kiln", tokens: 2..<3)]
        let fix = LineMerge.inserting("much", before: 2, in: words)!
        #expect(fix == (1..<1, "much"))
        let open = [span(1..<1, "very", .open), span(fix.tokens, fix.text, .fix)]
        #expect(LineMerge.text(tokens: line, spans: open) == "about very much the kiln")
        // Accept All settles the doubt: both words stay, in the same order.
        let settled = [span(1..<1, "very", .settled), span(fix.tokens, fix.text, .fix)]
        #expect(LineMerge.text(tokens: line, spans: settled) == "about very much the kiln")
    }

    func record(_ page: PageID, _ line: Int, _ r: Range<Int>, _ final: String, _ resolution: Resolution,
                main: String = "", second: String? = nil) -> CorrectionRecord {
        CorrectionRecord(pageID: page, line: line, tokens: r, mainReading: main, secondReading: second, final: final, resolution: resolution)
    }

    @Test func reopeningRestoresSettledDoubtsAndWordFixes() {
        let page = PageID()
        let settle = record(page, 0, 1..<2, "Mara", .typed, main: "Mira", second: "Mara")
        let fix = record(page, 0, 2..<3, "abort", .typedUnflagged)
        let fixAgain = record(page, 0, 2..<3, "above", .typedUnflagged)
        let cantRead = record(page, 0, 4..<5, "[?]", .unreadable)
        let doubtCantRead = record(page, 1, 0..<1, "[?]", .unreadable, main: "Bea")
        let lineEditDiff = record(page, 2, 0..<1, "Tell", .typedUnflagged)
        let glossary = record(page, 0, 3..<4, "a", .glossaryFix)
        let edits = [LineEdit(pageID: page, line: 2, before: "Call", after: "Tell"), LineEdit(pageID: page, line: 3, before: "x", after: "y"),
                     LineEdit(pageID: page, line: 3, before: "x", after: "x")]
        let doubts = [LineMerge.DoubtKey(line: 0, tokens: 1..<2, main: "Mira", second: "Mara"),
                      LineMerge.DoubtKey(line: 1, tokens: 0..<1, main: "Bea", second: nil)]
        let restored = LineMerge.restore([settle, fix, fixAgain, cantRead, doubtCantRead, lineEditDiff, glossary], edits: edits,
                                         doubts: doubts, reviewed: false)
        #expect(restored.edits == [2: "Tell"], "an edit back to the original is no edit")
        #expect(restored.settled == [0: settle, 1: doubtCantRead])
        #expect(restored.fixes == [fixAgain, cantRead], "the latest fix per tokens; the edited line's diff is not a fix")
    }

    @Test func unflaggedMarksSurviveWordInsertionsAndWholeLineEdits() {
        let page = PageID()
        let added = record(page, 0, 0..<0, "△", .typed)
        let inserted = record(page, 0, 0..<0, "Also", .typedUnflagged)
        let removed = record(page, 1, 0..<0, "", .typed, main: "·")
        let edit = LineEdit(pageID: page, line: 1, before: "Call", after: "Tell")
        let restored = LineMerge.restore([added, inserted, removed], edits: [edit], doubts: [], reviewed: false,
                                         unflaggedMarks: [0: "", 1: "·"])
        #expect(restored.markFixes == [0: added, 1: removed])
        #expect(restored.fixes == [inserted])
        #expect(restored.edits == [1: "Tell"])
    }

    @Test func aMarkFixNeedsTheSameOriginalMarkAndNoOtherReading() {
        let page = PageID()
        let flagged = record(page, 0, 0..<0, "·", .typed, main: "¿")
        let doubt = LineMerge.DoubtKey(line: 0, tokens: 0..<0, main: "¿", second: nil)
        let stale = record(page, 1, 0..<0, "·", .typed, main: "x")
        let insertion = record(page, 2, 0..<0, "Call", .typed, second: "Tell")
        let restored = LineMerge.restore([flagged, stale, insertion], edits: [], doubts: [doubt], reviewed: false,
                                         unflaggedMarks: [1: "-", 2: ""])
        #expect(restored.settled == [0: flagged])
        #expect(restored.markFixes.isEmpty && restored.fixes.isEmpty)
    }

    @Test func aReviewedPageRestoresNothing() {
        // Its transcript already holds every correction and edit: laying them over it again doubles them.
        let page = PageID()
        let mark = record(page, 0, 0..<0, "△", .typed, main: "-")
        let restored = LineMerge.restore([mark, record(page, 0, 1..<1, "big", .typedUnflagged), record(page, 0, 2..<3, "", .typedUnflagged)],
                                         edits: [LineEdit(pageID: page, line: 0, before: "a", after: "b")],
                                         doubts: [LineMerge.DoubtKey(line: 0, tokens: 2..<3, main: "x", second: nil)], reviewed: true,
                                         unflaggedMarks: [0: "-"])
        #expect(restored.markFixes.isEmpty)
        #expect(restored.edits.isEmpty && restored.settled.isEmpty && restored.fixes.isEmpty)
    }

    @Test func restoredAnswersMatchTheirDoubtsReadings() {
        // An unknown mark, an inserted line and a line-start insertion all sit at line 0, tokens 0..<0.
        let page = PageID()
        let doubts = [LineMerge.DoubtKey(line: 0, tokens: 0..<0, main: "¿", second: nil),
                      LineMerge.DoubtKey(line: 0, tokens: 0..<0, main: "", second: "Call mum"),
                      LineMerge.DoubtKey(line: 0, tokens: 0..<0, main: "", second: "Back at six")]
        let mum = record(page, 0, 0..<0, "Call mum", .choseSecond, second: "Call mum")
        let mark = record(page, 0, 0..<0, "↳", .typed, main: "¿")
        let stale = record(page, 0, 0..<0, "Gone", .typed, main: "", second: "No such reading")
        let markCantRead = record(page, 1, 0..<0, "¿", .unreadable, main: "¿")
        let restored = LineMerge.restore([mum, mark, stale, markCantRead], edits: [], doubts: doubts, reviewed: false)
        #expect(restored.settled == [0: mark, 1: mum])
        #expect(restored.fixes.isEmpty, "unmatched answers stay unattached, an unmatched mark is never a word fix")
    }

    @Test func fixingASettledWordSupersedesItsAnswer() {
        let page = PageID()
        let typed = record(page, 0, 1..<2, "bar", .typed, main: "x", second: "y")
        let again = LineMerge.resettled(typed, final: "baz")
        #expect(again.id == typed.id, "the same record, replaced")
        #expect(again.final == "baz" && again.resolution == .typed && again.mainReading == "x" && again.secondReading == "y")
        #expect(LineMerge.resettled(typed, final: "x").resolution == .acceptedMain)
        #expect(LineMerge.resettled(typed, final: "y").resolution == .choseSecond)
        #expect(LineMerge.resettled(typed, final: "baz [?]").resolution == .unreadable)
        #expect(Learning.misreads([again]).map(\.real) == ["baz"])
    }

    @Test func aFixStoresWhatTheMainReaderWrote() {
        let page = PageID(), box = NormalizedRect(x: 0.1, y: 0.2, width: 0.1, height: 0.02)
        let fix = LineMerge.correction(page: page, line: 3, tokens: 1..<3, read: tokens, final: "Mara above", box: box)
        #expect(fix.mainReading == "Mira about" && fix.final == "Mara above" && fix.resolution == .typedUnflagged && fix.wordBox == box)
        #expect(LineMerge.correction(page: page, line: 3, tokens: 2..<2, read: tokens, final: "all", box: nil).mainReading == "", "an insertion")
        #expect(LineMerge.correction(page: page, line: 3, tokens: 4..<5, read: tokens, final: "[?]", box: nil).resolution == .unreadable)
        #expect(LineMerge.correction(page: page, line: 3, tokens: 1..<3, read: tokens, final: "Mara [?]", box: nil).resolution == .unreadable,
                "Can't Read on one word of a group")
    }
}
