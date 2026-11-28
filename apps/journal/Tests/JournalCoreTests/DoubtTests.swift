import JournalCore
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
}
