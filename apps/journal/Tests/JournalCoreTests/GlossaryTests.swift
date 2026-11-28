import Foundation
import JournalCore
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

    @Test func quirkFixesADateHeadingBeforeTheDateRulesRun() {
        let quirk = GlossaryEntry(term: "11", kind: .quirk, misreads: ["77", "17"], mode: .fixSilently, note: "My 11 looks like 77")
        let review = Doubt.review(main: page("03/77/2026\n- Bought 77 nails"), second: nil, glossary: Glossary([quirk]))
        #expect(review.page.lines[0].text == "03/11/2026")
        #expect(review.page.lines[0].date == JournalDate(year: 2026, month: 11, day: 3))
        #expect(review.page.lines[1].text == "Bought 11 nails")
        #expect(review.flags.isEmpty)
        #expect(review.fixes.first == GlossaryFix(line: 0, tokens: 0..<1, original: "03/77/2026", term: "03/11/2026"))
    }
}
