import NibCore
import Testing

@Suite struct DoubtTests {
    let profile = JournalProfile.default
    func page(_ s: String) -> ParsedPage { ParsedPage(parsing: s, profile: profile) }

    @Test func wordDisagreementIsFlaggedWithBothReadings() {
        let flags = Doubt.flags(
            main: page("· Ask Pell about the harbour plan"),
            second: page("· Ask Bell about the harbour plan"))
        #expect(flags == [DoubtFlag(line: 0, tokens: 1..<2, reason: .disagreement(main: "Pell", second: "Bell"))])
    }

    @Test func caseAndPunctuationAreNotDisagreements() {
        #expect(Doubt.flags(main: page("- Lunch, then walk."), second: page("- lunch then Walk")).isEmpty)
    }

    @Test func extraLineInSecondReadingDoesNotShiftAlignment() {
        let flags = Doubt.flags(
            main: page("· Water the ferns\n- Rain all day\nx Fix the gate"),
            second: page("· Water the ferns\n- stray smudge words\n- Rain all day\nx Fix the gate"))
        #expect(flags == [DoubtFlag(line: 1, tokens: 0..<0, reason: .missingLine(second: "- stray smudge words"))])
    }

    @Test func extraLineInMainIsFlaggedWhole() {
        let flags = Doubt.flags(
            main: page("· Water the ferns\n- odd extra bit\nx Fix the gate"),
            second: page("· Water the ferns\nx Fix the gate"))
        #expect(flags == [DoubtFlag(line: 1, tokens: 0..<3, reason: .disagreement(main: "odd extra bit", second: ""))])
    }

    @Test func missingLineAfterTheLastLineUsesTheLineCount() {
        let end = Doubt.flags(main: page("· Water the ferns"), second: page("· Water the ferns\n- extra at the end"))
        #expect(end == [DoubtFlag(line: 1, tokens: 0..<0, reason: .missingLine(second: "- extra at the end"))])
        let empty = Doubt.flags(main: page(""), second: page("- only the second reader"))
        #expect(empty == [DoubtFlag(line: 0, tokens: 0..<0, reason: .missingLine(second: "- only the second reader"))])
    }

    @Test func dateLikeLineThatIsNotAHeadingIsFlagged() {
        let flags = Doubt.flags(main: page("Mon 12.03.2026\n- Rain\n2026-03-13\n- Paid 12/03/2026 rent"), second: nil)
        #expect(flags == [
            DoubtFlag(line: 0, tokens: 0..<2, reason: .invalidDate),
            DoubtFlag(line: 2, tokens: 0..<1, reason: .invalidDate),
        ])
    }

    @Test func missingWordInMainIsFlaggedAtItsPosition() {
        let flags = Doubt.flags(main: page("· Walk to market"), second: page("· Walk down to market"))
        #expect(flags == [DoubtFlag(line: 0, tokens: 1..<1, reason: .disagreement(main: "", second: "down"))])
    }

    @Test func unclearUnknownAndSignifierFlags() {
        let flags = Doubt.flags(
            main: page("¿ Sort the shed\n· Paint[?] fence"),
            second: page("> Sort the shed\nx Paint fence"))
        #expect(flags.contains(DoubtFlag(line: 0, tokens: 0..<0, reason: .signifierDisagreement(main: "¿", second: ">"))))
        #expect(flags.contains(DoubtFlag(line: 0, tokens: 0..<0, reason: .unknownSignifier)))
        #expect(flags.contains(DoubtFlag(line: 1, tokens: 0..<0, reason: .signifierDisagreement(main: "·", second: "x"))))
        #expect(flags.contains(DoubtFlag(line: 1, tokens: 0..<1, reason: .unclear)))
        #expect(flags.count == 4)
    }

    @Test func impossibleHeadingIsFlagged() {
        let flags = Doubt.flags(main: page("03/17/2026\n· Feed the cat"), second: nil)
        #expect(flags == [DoubtFlag(line: 0, tokens: 0..<1, reason: .invalidDate)])
    }

    @Test func headingEarlierThanPreviousIsFlagged() {
        let d = JournalDate(year: 2026, month: 3, day: 12)
        let samePage = Doubt.flags(main: page("12/03/2026\n- ok\n10/03/2026"), second: nil)
        #expect(samePage == [DoubtFlag(line: 2, tokens: 0..<1, reason: .dateBeforePrevious(d))])

        let previousPage = page("12/03/2026\n- ok").lastHeading
        let next = Doubt.flags(main: page("11/03/2026"), second: nil, previousHeading: previousPage)
        #expect(next == [DoubtFlag(line: 0, tokens: 0..<1, reason: .dateBeforePrevious(d))])
    }

    @Test func flagsOnOneSpanMergeIntoOneItemKeepingEveryReason() {
        let review = Doubt.review(main: page("03/17/2026\n¿ Call Pell[?] today"), second: page("03/11/2026\n· Call Bell today"), glossary: Glossary())
        #expect(review.flags.count == 6)
        #expect(review.items == [
            ReviewItem(line: 0, tokens: 0..<1, kind: .words,
                       reasons: [.disagreement(main: "03/17/2026", second: "03/11/2026"), .invalidDate], alternative: "03/11/2026"),
            ReviewItem(line: 1, tokens: 0..<0, kind: .mark,
                       reasons: [.signifierDisagreement(main: "¿", second: "·"), .unknownSignifier], alternative: "·"),
            ReviewItem(line: 1, tokens: 1..<2, kind: .words,
                       reasons: [.disagreement(main: "Pell", second: "Bell"), .unclear], alternative: "Bell"),
        ])
    }

    @Test func otherReadingPreservesSharedWordsInAGlossaryHighlight() throws {
        let glossary = Glossary([GlossaryEntry(term: "Blue Hall", kind: .project, misreads: ["Blue Hill"])])
        let review = Doubt.review(main: page("- Visit Blue Hill today"), second: page("- Visit Blue Mill today"), glossary: glossary)
        let item = try #require(review.items.first)
        #expect(item.tokens == 1..<3)
        #expect(item.alternative == "Blue Mill")
    }

    @Test func otherReadingAppliesEveryChangeInsideTheHighlight() {
        let glossary = Glossary([GlossaryEntry(term: "Hilltop", kind: .project, misreads: ["Old Blue Hill Road"])])
        let review = Doubt.review(main: page("- Visit Old Blue Hill Road today"),
                                  second: page("- Visit Blue North Hill Lane today"), glossary: glossary)
        #expect(review.items.map(\.tokens) == [1..<5])
        #expect(review.items.map(\.alternative) == ["Blue North Hill Lane"])
    }

    @Test func insertionsAtTheEdgesOfAHighlightStayIndependent() {
        let glossary = Glossary([GlossaryEntry(term: "Blue Hall", kind: .project, misreads: ["Blue Hill"])])
        let review = Doubt.review(main: page("- Visit Blue Hill today"),
                                  second: page("- Visit the Blue Hill station today"), glossary: glossary)
        #expect(review.items.map(\.kind) == [.insertWords, .words, .insertWords])
        #expect(review.items.map(\.alternative) == ["the", "Blue Hall", "station"])
    }

    @Test func overlappingWordFlagsMergeButMissingLinesStayApart() {
        let items = DoubtFlag.merged([
            DoubtFlag(line: 2, tokens: 3..<4, reason: .unclear),
            DoubtFlag(line: 2, tokens: 2..<4, reason: .glossaryNearMatch(term: "Vela Bay")),
            DoubtFlag(line: 2, tokens: 3..<4, reason: .disagreement(main: "Bey", second: "Bay")),
            DoubtFlag(line: 2, tokens: 0..<0, reason: .missingLine(second: "- one")),
            DoubtFlag(line: 2, tokens: 0..<0, reason: .missingLine(second: "- two")),
        ])
        #expect(items.map(\.kind) == [.insertLine, .insertLine, .words])
        #expect(items[2].tokens == 2..<4)
        #expect(items[2].reasons.count == 3)
        #expect(items[2].alternative == nil, "Without the page, a partial replacement would lose a word")
    }
}
