import JournalCore
import Testing

@Suite struct ProfileTests {
    @Test func defaultProfileIsValidWithFiveSignifiers() throws {
        let p = JournalProfile.default
        try p.validate()
        #expect(p.signifiers.map(\.symbol) == ["·", "x", ">", "-", "△"])
        #expect(p.signifier(for: "△")?.name == "Reflection")
        #expect(p.signifier(for: ">")?.meaning == .task(.moved))
        #expect(p.dateFormat == .dayMonthYear)
    }

    @Test func duplicateSymbolIsRefused() {
        var p = JournalProfile.default
        p.signifiers.append(Signifier(symbol: "x", name: "Cross", meaning: .note))
        #expect(throws: ProfileError.duplicateSymbol("x")) { try p.validate() }
    }

    @Test func dateFormatsParseAndFormat() {
        let d = JournalDate(year: 2026, month: 3, day: 9)
        for f in DateFormat.allCases { #expect(f.parse(f.format(d)) == d) }
        #expect(DateFormat.monthDayYear.parse("03/17/2026") == JournalDate(year: 2026, month: 3, day: 17))
        #expect(DateFormat.dayMonthYear.parse("03/17/2026")?.isValid == false)
        #expect(JournalDate(year: 2028, month: 2, day: 29).isValid)
        #expect(!JournalDate(year: 2026, month: 2, day: 29).isValid)
    }
}

@Suite struct ParserTests {
    let profile = JournalProfile.default

    @Test func parsesEntriesContinuationsHeadingsAndFooter() {
        let page = ParsedPage(parsing: """
        ```
        12/10/2026
        · Call Quill about the <u>kiln</u> order
          before lunch
        ¿ odd mark here
        - Lunch with Ondine[?] at the pier
        x Send [?] notes
        Page 14
        ```
        """, profile: profile)

        #expect(page.pageNumber == 14)
        #expect(page.lines.map(\.kind) == [.heading, .entry, .continuation, .entry, .entry, .entry])
        #expect(page.lines[0].date == JournalDate(year: 2026, month: 10, day: 12))
        #expect(page.lines[1].signifier == "·")
        #expect(page.lines[1].text == "Call Quill about the kiln order")
        #expect(page.lines[2].signifier == nil)
        #expect(page.lines[3].signifier == "¿")
        #expect(page.lines[4].tokens[2] == Token("Ondine", unclear: true))
        #expect(page.lines[5].tokens == [Token("Send", unclear: true), Token("notes")])
    }

    @Test func modifierStacksBeforeSignifier() {
        var p = profile
        p.signifiers.append(Signifier(symbol: "*", name: "Priority", meaning: .modifier))
        let line = ParsedPage(parsing: "* · Book the ferry", profile: p).lines[0]
        #expect(line.modifiers == ["*"])
        #expect(line.signifier == "·")
        #expect(line.text == "Book the ferry")
    }

    @Test func renderRoundTrips() {
        let text = "28/11/2026\n· Plan[?] the trip\n  with Bram\nPage 3"
        let page = ParsedPage(parsing: text, profile: profile)
        #expect(ParsedPage(parsing: page.text, profile: profile) == page)
    }
}

@Suite struct RelabelTests {
    let profile = JournalProfile.default

    @Test func unknownMarksBecomeTheNamedSignifierAndAreCounted() {
        let named = JournalProfile(signifiers: profile.signifiers + [Signifier(symbol: "↳", name: "Sub-item", meaning: .subItem)])
        let transcripts = ["¿ first sub\n· task\n¿ second sub", "- note\n¿ third"]
        #expect(ParsedPage.countLines(using: "¿", in: transcripts, profile: named) == 3)
        #expect(ParsedPage.relabel(transcripts[0], from: "¿", to: "↳", profile: named) == "↳ first sub\n· task\n↳ second sub")
        #expect(ParsedPage.countLines(using: "·", in: transcripts, profile: named) == 1)
    }

    @Test func deletedSignifierLinesBecomeNotes() {
        let star = Signifier(symbol: "*", name: "Priority", meaning: .modifier)
        let before = JournalProfile(signifiers: profile.signifiers + [star, Signifier(symbol: "o", name: "Event", meaning: .note)])
        var after = before
        after.signifiers.removeAll { $0.symbol == "o" }
        let text = "o Market day\n* o Big launch\n· o-ring order\nPage 4"
        #expect(ParsedPage.relabel(text, from: "o", to: after.noteSymbol, profile: after) == "- Market day\n* - Big launch\n· o-ring order\nPage 4")
        #expect(ParsedPage.countLines(using: "o", in: [text], profile: after) == 2)
    }
}
