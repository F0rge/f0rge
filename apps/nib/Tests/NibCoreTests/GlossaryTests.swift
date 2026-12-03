import Foundation
import NibCore
import Testing

@Suite struct GlossaryTests {
    let profile = JournalProfile.default
    let pageID = UUID()
    func page(_ s: String) -> ParsedPage { ParsedPage(parsing: s, profile: profile) }

    @Test func knownMisreadIsFixedSilentlyOrHighlightedByMode() {
        let glossary = Glossary([
            GlossaryEntry(term: "Tamsin", kind: .person, misreads: ["Tarsin"], mode: .fixSilently),
            GlossaryEntry(term: "QRB", kind: .acronym, misreads: ["ORB"]),
        ])
        let result = glossary.apply(to: page("· Ask Tarsin, then the ORB"))
        #expect(result.page.lines[0].text == "Ask Tamsin, then the ORB")
        #expect(result.fixes == [GlossaryFix(line: 0, tokens: 1..<2, original: "Tarsin,", term: "Tamsin")])
        #expect(result.flags == [DoubtFlag(line: 0, tokens: 4..<5, reason: .glossaryMisread(term: "QRB"))])
    }

    @Test func leavingHabitStopsSilentFixesButEnteringItKeepsThem() {
        let habit = GlossaryEntry(term: "11", kind: .quirk, misreads: ["77"], mode: .fixSilently)
        #expect(habit.changingKind(to: .project).mode == .highlight)
        #expect(habit.changingKind(to: .project).kind == .project)
        #expect(habit.changingKind(to: .quirk).mode == .fixSilently)
        let person = GlossaryEntry(term: "Tamsin", kind: .person, mode: .fixSilently)
        #expect(person.changingKind(to: .quirk).mode == .fixSilently)
        #expect(person.changingKind(to: .acronym).mode == .fixSilently)
    }

    @Test func silentFixAppliesToBothReadingsSoItRaisesNoDisagreement() {
        let glossary = Glossary([GlossaryEntry(term: "Tamsin", kind: .person, misreads: ["Tarsin", "Tasmin"], mode: .fixSilently)])
        let review = Doubt.review(main: page("- Tarsin rang"), second: page("- Tasmin rang"), glossary: glossary)
        #expect(review.page.lines[0].text == "Tamsin rang")
        #expect(review.flags.isEmpty)
        #expect(review.fixes.count == 1)
    }

    @Test func nearMatchIsFlaggedEvenWhenReadersAgree() {
        let glossary = Glossary([GlossaryEntry(term: "Lindqvist", kind: .person)])
        let review = Doubt.review(main: page("- Met Lindqvest today"), second: page("- Met Lindqvest today"), glossary: glossary)
        #expect(review.flags == [DoubtFlag(line: 0, tokens: 1..<2, reason: .glossaryNearMatch(term: "Lindqvist"))])
    }

    @Test func shortTermsOnlyMatchExactly() {
        let glossary = Glossary([GlossaryEntry(term: "Odo", kind: .person)])
        #expect(glossary.apply(to: page("- Ode to joy")).flags.isEmpty)
    }

    func correction(_ main: String, _ second: String?, _ final: String, _ r: Resolution) -> CorrectionRecord {
        CorrectionRecord(pageID: pageID, line: 0, tokens: 0..<1, mainReading: main, secondReading: second, final: final, resolution: r)
    }

    @Test func correctionsBehindASuggestionMatchItsNormalisedKeys() {
        let corrections = [
            correction("Marbel", nil, "Morwen", .typed),
            correction("marbel,", nil, "Morwen,", .typed),
            correction("Marbel", nil, "Morwen", .acceptedMain),
            correction("Marbel", nil, "Tamsin", .typed),
        ]
        let s = try! #require(Glossary().suggestions(from: corrections).first)
        #expect(Glossary().corrections(behind: s, in: corrections) == Array(corrections.prefix(2)))
    }

    @Test func correctingTheSameMisreadTwiceSuggestsAnEntryThatReachesThePrompt() {
        let corrections = [
            correction("Marbel", "Morwel", "Morwen", .typed),
            correction("Marbel", "Morwen", "Morwen", .choseSecond),
            correction("Tide", "Tidy", "Tide", .acceptedMain),
        ]
        let suggestions = Glossary().suggestions(from: corrections)
        #expect(suggestions == [GlossarySuggestion(term: "Morwen", misreads: ["Marbel", "Morwel"], count: 2)])

        let approved = GlossaryEntry(term: suggestions[0].term, kind: .person, misreads: suggestions[0].misreads)
        let prompt = ReaderPrompt.build(profile: profile, glossary: [approved], examples: [])
        #expect(prompt.contains("Morwen (person), not Marbel or Morwel"))
    }

    @Test func acceptingTheMainReadingNeverSuggests() {
        let corrections = [correction("Tide", "Tidy", "Tide", .acceptedMain), correction("Tide", "Tidy", "Tide", .acceptedMain)]
        #expect(Glossary().suggestions(from: corrections).isEmpty)
        #expect(Resolution.acceptedMain.teaches, "still counts for example pages")
        #expect(!Resolution.acceptedMain.suggestsGlossary)
    }

    @Test func possessivesMatchTheirTerm() {
        let glossary = Glossary([
            GlossaryEntry(term: "Tamsin", kind: .person, misreads: ["Tarsin"], mode: .fixSilently),
            GlossaryEntry(term: "QRB", kind: .acronym, misreads: ["ORB"]),
            GlossaryEntry(term: "Lindqvist", kind: .person),
        ])
        let result = glossary.apply(to: page("· Feed Tarsin's cat, ask the ORB’s chair and Lindqvest's aunt"))
        #expect(result.page.lines[0].text == "Feed Tamsin's cat, ask the ORB’s chair and Lindqvest's aunt")
        #expect(result.flags.map(\.reason) == [.glossaryMisread(term: "QRB"), .glossaryNearMatch(term: "Lindqvist")])

        let docs = JournalDocument.assemble([ReviewedPage(id: UUID(), type: .daily, page: page("01/06/2026\n- Saw Morwen's boat"))])
        let entry = GlossaryEntry(term: "Morwen", kind: .person)
        #expect(Glossary([entry]).documents(mentioning: entry, in: docs).count == 1)
    }

    @Test func acceptAllAndGlossaryFixesNeverTeach() {
        let corrections = [
            correction("Marbel", "Morwen", "Morwen", .acceptAll),
            correction("Marbel", "Morwen", "Morwen", .acceptAll),
            correction("Marbel", nil, "Morwen", .glossaryFix),
            correction("Marbel", nil, "Morwen", .glossaryFix),
        ]
        #expect(Glossary().suggestions(from: corrections).isEmpty)
    }

    @Test func knownTermOnlySuggestsNewMisreads() {
        let glossary = Glossary([GlossaryEntry(term: "Morwen", kind: .person, misreads: ["Marbel"])])
        let twice = [correction("Marbel", nil, "Morwen", .typed), correction("Marbel", nil, "Morwen", .typed)]
        #expect(glossary.suggestions(from: twice).isEmpty)
        let newMisread = twice + [correction("Merwin", nil, "Morwen", .typed)]
        #expect(glossary.suggestions(from: newMisread) == [GlossarySuggestion(term: "Morwen", misreads: ["Merwin"], count: 2)])
    }

    @Test func termListsTheDaysThatMentionIt() {
        func reviewed(_ s: String) -> ReviewedPage { ReviewedPage(id: UUID(), type: .daily, page: page(s)) }
        let docs = JournalDocument.assemble([reviewed("01/06/2026\n- Saw Morwen\n02/06/2026\n- Alone\n03/06/2026\n- Morwen again")])
        let entry = GlossaryEntry(term: "Morwen", kind: .person)
        #expect(Glossary([entry]).documents(mentioning: entry, in: docs).map(\.id) == [docs[0].id, docs[2].id])
    }

    let quirk = GlossaryEntry(term: "11", kind: .quirk, misreads: ["77", "17"], mode: .fixSilently, note: "My 11 looks like 77")

    @Test func quirkFixesAnInvalidDateHeadingButOnlyHighlightsBodyText() {
        let review = Doubt.review(main: page("03/77/2026\n- Bought 77 nails"), second: nil, glossary: Glossary([quirk]))
        #expect(review.page.lines[0].text == "03/11/2026")
        #expect(review.page.lines[0].date == JournalDate(year: 2026, month: 11, day: 3))
        #expect(review.page.lines[1].text == "Bought 77 nails")
        #expect(review.flags == [DoubtFlag(line: 1, tokens: 1..<2, reason: .glossaryMisread(term: "11"))])
        #expect(review.fixes == [GlossaryFix(line: 0, tokens: 0..<1, original: "03/77/2026", term: "03/11/2026")])
    }

    @Test func quirkLeavesAValidInOrderDateHeadingUnflagged() {
        let review = Doubt.review(main: page("17/03/2026\n- Quiet day"), second: nil, glossary: Glossary([quirk]),
                                  previousHeading: JournalDate(year: 2026, month: 3, day: 16))
        #expect(review.page.lines[0].text == "17/03/2026")
        #expect(review.page.lines[0].date == JournalDate(year: 2026, month: 3, day: 17))
        #expect(review.fixes.isEmpty)
        #expect(review.flags.isEmpty)
    }

    @Test func quirkLeavesAValidDateHeadingUnflaggedWithoutAPreviousOne() {
        let review = Doubt.review(main: page("17/03/2026"), second: nil, glossary: Glossary([quirk]))
        #expect(review.page.lines[0].text == "17/03/2026")
        #expect(review.fixes.isEmpty)
        #expect(review.flags.isEmpty)
    }

    @Test func quirkFlagsAnInvalidHeadingTheSwapCannotRescue() {
        // 77/03 swaps to 11/03, still earlier than 16/03.
        let review = Doubt.review(main: page("77/03/2026"), second: nil, glossary: Glossary([quirk]),
                                  previousHeading: JournalDate(year: 2026, month: 3, day: 16))
        #expect(review.page.lines[0].text == "77/03/2026")
        #expect(review.fixes.isEmpty)
        #expect(review.flags.contains(DoubtFlag(line: 0, tokens: 0..<1, reason: .glossaryMisread(term: "11"))))
    }

    @Test func quirkFlagsAnOutOfOrderHeadingTheSwapCannotRescue() {
        // 17/03 is before 20/03; the swap gives 11/03, still before it.
        let review = Doubt.review(main: page("17/03/2026"), second: nil, glossary: Glossary([quirk]),
                                  previousHeading: JournalDate(year: 2026, month: 3, day: 20))
        #expect(review.page.lines[0].text == "17/03/2026")
        #expect(review.fixes.isEmpty)
        #expect(review.flags.contains(DoubtFlag(line: 0, tokens: 0..<1, reason: .glossaryMisread(term: "11"))))
    }

    @Test func quirkFixesAHeadingEarlierThanThePreviousOne() {
        let quirk = GlossaryEntry(term: "11", kind: .quirk, misreads: ["7"], mode: .fixSilently)
        let previous = JournalDate(year: 2026, month: 3, day: 10)
        let review = Doubt.review(main: page("7/03/2026"), second: nil, glossary: Glossary([quirk]), previousHeading: previous)
        #expect(review.page.lines[0].date == JournalDate(year: 2026, month: 3, day: 11))
        #expect(review.flags.isEmpty)
    }
}
