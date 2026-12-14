import NibCore
import Testing

@Suite struct MarkChoiceTests {
    let priority = Signifier(symbol: "*", name: "Priority", meaning: .modifier)
    let subItem = Signifier(symbol: "↳", name: "Sub-item", meaning: .subItem)
    let scheduled = Signifier(symbol: ">>", name: "Scheduled", meaning: .task(.scheduled))

    var profile: JournalProfile {
        JournalProfile(signifiers: JournalProfile.default.signifiers + [priority, subItem, scheduled])
    }

    @Test func choosingABaseKeepsThePrefixesAndReplacesOnlyTheMark() throws {
        let reflection = try #require(profile.signifier(for: "△"))
        #expect(profile.choosing(reflection, in: "") == "△")
        #expect(profile.choosing(reflection, in: "¿") == "△")
        #expect(profile.choosing(reflection, in: "* ↳ ·") == "* ↳ △")
        #expect(profile.choosing(reflection, in: "* ↳ △") == "* ↳ △")
        #expect(profile.choosing(scheduled, in: "↳") == "↳ >>")
    }

    @Test func togglingPrefixesWorksWithOrWithoutABase() {
        #expect(profile.choosing(priority, in: "") == "*")
        #expect(profile.choosing(priority, in: "*") == "")
        #expect(profile.choosing(subItem, in: "¿") == "↳")
        #expect(profile.choosing(priority, in: "↳") == "* ↳")
        #expect(profile.choosing(subItem, in: "* x") == "* ↳ x")
        #expect(profile.choosing(subItem, in: "* ↳ x") == "* x")
        #expect(profile.choosing(priority, in: "* ↳ x") == "↳ x")
    }

    @Test func customChoiceRoundTripsWithoutChangingTheWords() throws {
        let marks = profile.choosing(scheduled, in: "* ↳ ¿")
        let page = ParsedPage(parsing: "\(marks) Mend the kite", profile: profile)
        let line = try #require(page.lines.first)
        #expect(line.modifiers == ["*", "↳"])
        #expect(line.signifier == ">>")
        #expect(line.text == "Mend the kite")
        #expect(ParsedPage(parsing: page.text, profile: profile) == page)
    }

    @Test func clearingAMarkMustLeaveTheWordsIntact() {
        #expect(profile.canApply(marks: "", to: "after lunch"))
        #expect(!profile.canApply(marks: "", to: "x marks the spot"))
        #expect(!profile.canApply(marks: "", to: "& more"))
        #expect(!profile.canApply(marks: "", to: "Page 7"))
        #expect(!profile.canApply(marks: "", to: "10/11/2026"))
        #expect(!profile.canApply(marks: "", to: ""))
        #expect(!profile.canApply(marks: "* ↳", to: "x marks the spot"))
        #expect(profile.canApply(marks: "* ↳ ·", to: "x marks the spot"))
    }

    @Test func namesDescribeEveryMarkInOrder() {
        var p = profile
        p.signifiers.append(Signifier(symbol: "○", name: "", meaning: .note))
        #expect(p.markName("") == "No mark")
        #expect(p.markName("¿") == "Unknown mark")
        #expect(p.markName("* ↳ >>") == "Priority, Sub-item, Scheduled")
        #expect(p.markName("○") == "○")
        #expect(p.markName("★") == "★")
    }
}
