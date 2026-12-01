import Foundation
import NibCore
import Testing

/// Synthetic pages and fixes only.
@Suite struct LearningTests {
    let pages = (0..<12).map { _ in PageID() }

    func fix(_ page: PageID, _ read: String, _ real: String, _ resolution: Resolution = .typed, at t: Double = 0) -> CorrectionRecord {
        CorrectionRecord(pageID: page, line: 0, tokens: 0..<1, mainReading: read, final: real, resolution: resolution,
                         timestamp: Date(timeIntervalSinceReferenceDate: t))
    }

    @Test func onlyRealFixesCount() {
        let p = pages[0]
        #expect(Learning.isFix(fix(p, "Mira", "Mara")))
        #expect(Learning.isFix(fix(p, "Mira", "Mara", .choseSecond)))
        #expect(Learning.isFix(fix(p, "Mira", "Mara", .typedUnflagged)))
        #expect(Learning.isFix(fix(p, "", "kiln", .typedUnflagged)), "an inserted word")
        #expect(!Learning.isFix(fix(p, "Mira", "[?]", .unreadable)))
        #expect(!Learning.isFix(fix(p, "Mira", "[?]", .typedUnflagged)), "Can't Read on an unflagged word")
        #expect(!Learning.isFix(fix(p, "Mira", "Mira", .acceptedMain)))
        #expect(!Learning.isFix(fix(p, "Mira", "Mara", .acceptAll)))
        #expect(!Learning.isFix(fix(p, "Mira", "Mara", .glossaryFix)))
        #expect(!Learning.isFix(fix(p, "mira,", "Mira", .typed)), "case and punctuation are not a fix")
    }

    @Test func examplesAreTheMostCorrectedRecentPagesInJournalOrder() {
        var fixes: [CorrectionRecord] = []
        fixes += (0..<5).map { _ in fix(pages[0], "a", "b") } // outside the window of 10
        fixes += (0..<3).map { _ in fix(pages[4], "a", "b") }
        fixes += (0..<3).map { _ in fix(pages[9], "a", "b") }
        fixes += (0..<1).map { _ in fix(pages[7], "a", "b") }
        fixes += (0..<9).map { _ in fix(pages[5], "a", "a", .acceptedMain) } // looked at, nothing wrong
        fixes += [fix(pages[2], "a", "b"), fix(pages[3], "a", "b")]
        let picked = Learning.examplePages(reviewed: pages, corrections: fixes, count: 3)
        // 4 and 9 have three fixes; of the one-fix pages 2, 3 and 7, the latest (7) wins the tie.
        #expect(picked == [pages[4], pages[7], pages[9]])
        #expect(Learning.examplePages(reviewed: Array(pages.prefix(2)), corrections: [], count: 3) == Array(pages.prefix(2)))
        #expect(Learning.examplePages(reviewed: pages, corrections: fixes, count: 0).isEmpty)
    }

    @Test func misreadsAreDistinctRecentFixesCapped() {
        let p = pages[0]
        let fixes = [
            fix(p, "Mira", "Mara", at: 1), fix(p, "mira", "Mara", .typedUnflagged, at: 5), fix(p, "Odle", "Odile", .choseSecond, at: 3),
            fix(p, "", "kiln", .typedUnflagged, at: 9), fix(p, "lark", "[?]", .unreadable, at: 8), fix(p, "net", "net", .acceptedMain, at: 7),
        ]
        #expect(Learning.misreads(fixes) == [Misread(read: "mira", real: "Mara"), Misread(read: "Odle", real: "Odile")])
        let many = (0..<50).map { fix(p, "w\($0)", "x\($0)", at: Double($0)) }
        let capped = Learning.misreads(many)
        #expect(capped.count == 30)
        #expect(capped.first == Misread(read: "w49", real: "x49"))
    }

    @Test func misreadsAreShortPhrasesOnly() {
        let p = pages[0]
        let fixes = [
            fix(p, "Mira Pell", "Mara Pell", at: 1),
            fix(p, "one two three", "uno dos tres", at: 2),
            fix(p, "one two three four", "a b c d", at: 3), // four words read
            fix(p, "lark", "the long way home", at: 4),     // four words real
            fix(p, String(repeating: "x", count: 41), "short", at: 5),
            fix(p, "short", String(repeating: "y", count: 41), at: 6),
            fix(p, String(repeating: "z", count: 40), "ok", at: 7),
        ]
        #expect(Learning.misreads(fixes).map(\.real) == ["ok", "uno dos tres", "Mara Pell"])
    }

    @Test func namesComeFromRecentDaysNotSentenceStarts() {
        func day(_ d: Int, _ month: Int = 3, _ texts: [String]) -> JournalDocument {
            JournalDocument(id: "\(month)-\(d)", kind: .day(JournalDate(year: 2026, month: month, day: d)), pageIDs: [],
                            entries: texts.map { Entry(signifier: "·", text: $0) })
        }
        let docs = [
            day(1, 2, ["Lunch with Quill at noon"]), // weeks before the latest day
            day(20, 3, ["Call Ondine about the Kiln. Then sleep", "Meet Ondine and Tomas, then the Brindle Works crew"]),
            day(25, 3, ["I think Ondine (and I) went to see Pell's boat"]),
        ]
        let glossary = [GlossaryEntry(term: "Brindle Works", kind: .project), GlossaryEntry(term: "Lark", kind: .person),
                        GlossaryEntry(term: "11", kind: .quirk, misreads: ["77"])]
        let names = Learning.names(in: docs, glossary: glossary, days: 14)
        #expect(names == ["Ondine", "Brindle", "Brindle Works", "Kiln", "Pell", "Tomas", "Works"])
        #expect(!names.contains("Then"), "after a full stop")
        #expect(!names.contains("Quill"), "older than 14 days")
        #expect(Learning.names(in: docs, glossary: glossary, limit: 2).count == 2)
        #expect(Learning.names(in: [], glossary: glossary).isEmpty)
    }

    @Test func calibrationCountsMarksAgainstFixes() {
        let profile = JournalProfile.default
        let readings = [pages[0]: ParsedPage(parsing: "· Call Mira[?] about [?]\n· Pay rent", profile: profile),
                        pages[1]: ParsedPage(parsing: "· Water the plants[?]", profile: profile)]
        let fixes = [fix(pages[0], "Mira", "Mara"), fix(pages[1], "Water", "Wash", .typedUnflagged), fix(pages[1], "rent", "rent", .acceptedMain),
                     fix(pages[5], "x", "y")]
        #expect(Learning.calibration(mainReadings: readings, corrections: fixes) == Calibration(pages: 2, marked: 3, fixed: 2))
        #expect(Learning.calibration(mainReadings: [:], corrections: fixes) == nil)
    }

    @Test func fixesPerPageComparesTheLastPagesWithThoseBefore() throws {
        var fixes = (0..<4).map { _ in fix(pages[0], "a", "b") } + (0..<6).map { _ in fix(pages[11], "a", "b") }
        fixes.append(fix(pages[11], "a", "a", .acceptedMain))
        let rate = try #require(Learning.fixesPerPage(reviewed: pages, corrections: fixes, last: 10))
        #expect(rate.now == 0.6)
        #expect(rate.before == 2.0, "pages 0 and 1")
        #expect(try #require(Learning.fixesPerPage(reviewed: Array(pages.prefix(3)), corrections: fixes)).before == nil)
        #expect(Learning.fixesPerPage(reviewed: [], corrections: fixes) == nil)
    }

    @Test func promptAddsMisreadsNamesAndCalibrationInOrder() {
        let context = ReaderContext(misreads: [Misread(read: "Mira", real: "Mara")], names: ["Ondine", "Kiln"],
                                    calibration: Calibration(pages: 10, marked: 4, fixed: 23))
        let prompt = ReaderPrompt.build(profile: .default, glossary: [], examples: [ParsedPage(parsing: "· Mend the net", profile: .default)],
                                        context: context)
        let misreads = try! #require(prompt.range(of: "Misreads in this handwriting (read → really written):\n- Mira → Mara"))
        let names = try! #require(prompt.range(of: "Names and terms from recent days, spelled exactly like this: Ondine, Kiln"))
        let calibration = try! #require(prompt.range(of: "On the last 10 pages you marked 4 words [?] and the writer corrected 23."))
        let examples = try! #require(prompt.range(of: "--- Example 1 ---"))
        #expect(misreads.lowerBound < names.lowerBound && names.lowerBound < calibration.lowerBound)
        #expect(calibration.lowerBound < examples.lowerBound)
        #expect(prompt.contains("would not bet 9 in 10 on"))
        #expect(ReaderPrompt.build(profile: .default, glossary: [], examples: []) == ReaderPrompt.build(profile: .default, glossary: [], examples: [], context: .init()))
        #expect(!ReaderPrompt.build(profile: .default, glossary: [], examples: []).contains("Misreads"))
    }

    @Test func learningIsGatedByItsSettingAndGlossaryTermsByTheGlossarySetting() {
        let day = JournalDocument(id: "d", kind: .day(JournalDate(year: 2026, month: 3, day: 2)), pageIDs: [pages[0]],
                                  entries: [Entry(signifier: "·", text: "Saw Ondine at Brindle Works")])
        let glossary = [GlossaryEntry(term: "Brindle Works", kind: .project)]
        let fixes = [fix(pages[0], "Mira", "Mara")]
        let readings = [pages[0]: ParsedPage(parsing: "· Call Mira[?]", profile: .default)]
        func context(learn: Bool, useGlossary: Bool) -> ReaderContext {
            Learning.context(learn: learn, useGlossary: useGlossary, corrections: fixes, documents: [day], glossary: glossary, mainReadings: readings)
        }
        let on = context(learn: true, useGlossary: true)
        #expect(on.misreads == [Misread(read: "Mira", real: "Mara")])
        #expect(on.names.contains("Brindle Works"))
        #expect(on.calibration == Calibration(pages: 1, marked: 1, fixed: 1))
        let noGlossary = context(learn: true, useGlossary: false)
        #expect(!noGlossary.names.contains("Brindle Works"), "Glossary Off: no glossary terms")
        #expect(noGlossary.names.contains("Ondine"))
        #expect(context(learn: false, useGlossary: true) == ReaderContext(), "Learn from my fixes Off: nothing")

        var many: [CorrectionRecord] = (0..<5).map { _ in fix(pages[1], "a", "b") }
        many.append(fix(pages[9], "a", "b"))
        #expect(Learning.examplePages(reviewed: pages, corrections: many, count: 2, byFixes: false) == [pages[10], pages[11]],
                "Off: the last pages, as before")
        #expect(Learning.examplePages(reviewed: pages, corrections: many, count: 2) == [pages[9], pages[11]])
    }

    @Test func onlyTheMainReaderGetsWhatYourFixesTaught() {
        let context = ReaderContext(misreads: [Misread(read: "Mira", real: "Mara")], names: ["Ondine"],
                                    calibration: Calibration(pages: 10, marked: 4, fixed: 23))
        let example = ParsedPage(parsing: "· Mend the net", profile: .default)
        let prompts = ReaderPrompt.prompts(profile: .default, glossary: [], examples: [example], context: context)
        #expect(prompts.main == ReaderPrompt.build(profile: .default, glossary: [], examples: [example], context: context))
        #expect(prompts.second == ReaderPrompt.build(profile: .default, glossary: [], examples: [example]))
        for text in ["Misreads", "Mira", "Ondine", "would not bet"] { #expect(!prompts.second.contains(text)) }
        #expect(prompts.second.contains("--- Example 1 ---"), "examples go to both, as before")
    }

    @Test func unreadableWordsAndMarksAreCountedPerDay() {
        let doc = JournalDocument(id: "d", kind: .undated, pageIDs: [], entries: [
            Entry(signifier: "·", text: "Call [?] about the [?]"), Entry(signifier: JournalProfile.unknownSymbol, text: "odd mark"),
            Entry(signifier: "·", text: "Pay rent[?]"),
        ])
        #expect(doc.unreadableCount == 3)
    }

    @Test func lineChangesAreWordSpans() {
        func spans(_ a: String, _ b: String) -> [String] {
            let x = a.split(separator: " ").map(String.init), y = b.split(separator: " ").map(String.init)
            return Learning.changes(from: x, to: y).map { "\($0.before.lowerBound)-\($0.before.upperBound)>\($0.after.lowerBound)-\($0.after.upperBound)" }
        }
        #expect(spans("Call Mira about rent", "Call Mara about rent") == ["1-2>1-2"])
        #expect(spans("Call Mira about rent", "Call Mira about the rent") == ["3-3>3-4"], "an inserted word")
        #expect(spans("Call Mira about rent", "Call about rent") == ["1-2>1-1"])
        #expect(spans("Call Mira about rent", "Phone Mara about rent today") == ["0-2>0-2", "4-4>4-5"])
        #expect(spans("same words", "same words").isEmpty)
        #expect(spans("", "new line") == ["0-0>0-2"])
    }

    @Test func lineEditsBecomeFixesOverTheTokensTheyReplaced() {
        // "Call" "Mira" (token 1) then a settled doubt that became two words (tokens 2..<4), then "rent" (token 4).
        let words: Learning.LineWords = [("Call", 0..<1), ("Mira", 1..<2), ("the", 2..<4), ("kiln", 2..<4), ("rent", 4..<5)]
        let read = ["Call", "Mira", "he", "kilt", "rent"] // what the main reader wrote, token by token
        let box = NormalizedRect(x: 0.1, y: 0.2, width: 0.05, height: 0.02)
        let page = pages[0]
        let fixes = Learning.lineFixes(page: page, line: 3, words: words, read: read, after: "Call Mara the kiln and rent") { $0 == 1..<2 ? box : nil }
        #expect(fixes.map(\.tokens) == [1..<2, 4..<4])
        #expect(fixes.map(\.mainReading) == ["Mira", ""])
        #expect(fixes.map(\.final) == ["Mara", "and"])
        #expect(fixes.allSatisfy { $0.resolution == .typedUnflagged && $0.line == 3 && $0.pageID == page })
        #expect(fixes[0].wordBox == box)
        #expect(fixes[1].wordBox == nil)
        #expect(Learning.lineFixes(page: page, line: 3, words: words, read: read, after: "Call the rent").map(\.tokens) == [1..<2, 2..<4], "two deletions")
        #expect(Learning.lineFixes(page: page, line: 3, words: words, read: read, after: "Call Mira the kiln rent now").map(\.tokens) == [5..<5])
        #expect(Learning.lineFixes(page: page, line: 3, words: words, read: read, after: "Call Mira the kiln rent").isEmpty)
    }

    @Test func aLineFixIsAgainstTheReaderNotAnEarlierAnswer() {
        // Token 1 was read "Mira" and settled as "Mara"; the line is then edited to "Maria".
        let words: Learning.LineWords = [("Call", 0..<1), ("Mara", 1..<2), ("now", 2..<3)]
        let fixes = Learning.lineFixes(page: pages[0], line: 0, words: words, read: ["Call", "Mira", "now"], after: "Call Maria now")
        #expect(fixes.map(\.mainReading) == ["Mira"], "the main reader's words, never your own earlier answer")
        #expect(fixes.map(\.final) == ["Maria"])
        #expect(Learning.misreads(fixes) == [Misread(read: "Mira", real: "Maria")])
    }

    @Test func newResolutionsRoundTripAndTeachOrNot() {
        #expect(Resolution(rawValue: "typedUnflagged") == .typedUnflagged)
        #expect(Resolution(rawValue: "unreadable") == .unreadable)
        #expect(Resolution.typedUnflagged.teaches && Resolution.typedUnflagged.suggestsGlossary)
        #expect(!Resolution.unreadable.teaches && !Resolution.unreadable.suggestsGlossary)
    }
}
