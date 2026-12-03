import Foundation
import NibCore
import Testing

@Suite struct DaysTests {
    let profile = JournalProfile.default
    func reviewed(_ s: String, _ type: PageType = .daily) -> ReviewedPage {
        ReviewedPage(id: UUID(), type: type, page: ParsedPage(parsing: s, profile: profile))
    }

    /// After a reorder, notebooks can interleave in page order: a page carries on its own notebook's day, never the
    /// day of the notebook read just before it.
    @Test func daysRunWithinANotebook() {
        let a = UUID(), b = UUID()
        let p = { (s: String, nb: UUID, order: Int) in
            PageRecord(notebookID: nb, order: order, imageFile: "Images/\(order).jpg", status: .reviewed, transcript: s)
        }
        let a1 = p("01/04/2026\n- Planted beans", a, 1)
        let b1 = p("- Undated sketch notes", b, 2)
        let a2 = p("  by the fence\n- Watered", a, 3)
        let b2 = p("05/04/2026\n- Trip", b, 4)
        let docs = JournalDocument.days(from: [a1, b1, a2, b2], profile: profile)
        #expect(docs.map(\.kind) == [.day(JournalDate(year: 2026, month: 4, day: 1)), .undated, .day(JournalDate(year: 2026, month: 4, day: 5))])
        #expect(docs[0].pageIDs == [a1.id, a2.id])
        #expect(docs[0].text == "- Planted beans by the fence\n- Watered")
        #expect(docs[1].pageIDs == [b1.id])
        // Pages that are not reviewed are left out.
        var waiting = p("02/04/2026\n- x", a, 5)
        waiting.status = .toReview
        #expect(JournalDocument.days(from: [a1, waiting], profile: profile).count == 1)
    }

    /// Where a note on a page line sits in its day: under the entry that line belongs to, a continuation at the top of
    /// the next page included; nil (the heading) for the heading line.
    @Test func entryOfALineFollowsReadingOrderAcrossPages() {
        let p1 = reviewed("01/04/2026\n- Quiet morning\n· Post the parcel")
        let p2 = reviewed("  to Vela\nx Swept the yard")
        let day = JournalDocument.assemble([p1, p2])[0]
        #expect(day.entryIndex(page: p1.id, line: 0) == nil)
        #expect(day.entryIndex(page: p1.id, line: 1) == 0)
        #expect(day.entryIndex(page: p1.id, line: 2) == 1)
        #expect(day.entryIndex(page: p2.id, line: 0) == 1)
        #expect(day.entryIndex(page: p2.id, line: 1) == 2)
        #expect(day.entryIndex(page: UUID(), line: 0) == nil)
    }

    @Test func dayAcrossTwoPagesIsOneDayReferencingBoth() {
        let p1 = reviewed("01/04/2026\n- Quiet morning\n02/04/2026\n· Post the parcel\n  to Vela")
        let p2 = reviewed("  before noon\nx Swept the yard\n03/04/2026\n- Rain")
        let docs = JournalDocument.assemble([p1, p2])

        #expect(docs.map(\.kind) == [
            .day(JournalDate(year: 2026, month: 4, day: 1)),
            .day(JournalDate(year: 2026, month: 4, day: 2)),
            .day(JournalDate(year: 2026, month: 4, day: 3)),
        ])
        #expect(docs[0].pageIDs == [p1.id])
        #expect(docs[1].pageIDs == [p1.id, p2.id])
        #expect(docs[1].text == "· Post the parcel to Vela before noon\nx Swept the yard")
        #expect(docs[2].pageIDs == [p2.id])
    }

    @Test func startIsTheFirstPageAndLineOfTheDocument() {
        let p1 = reviewed("- carried over\n01/04/2026\n- a"), p2 = reviewed("Review", .monthlyReview)
        let docs = JournalDocument.assemble([p1, p2])
        #expect(docs.map { $0.start?.page } == [p1.id, p1.id, p2.id])
        #expect(docs.map { $0.start?.line } == [0, 1, 0])
        #expect(JournalDocument(id: "not-a-start", kind: .undated, pageIDs: [], entries: []).start == nil)
    }

    @Test func repeatedHeadingContinuesTheDay() {
        let docs = JournalDocument.assemble([reviewed("05/04/2026\n- one"), reviewed("05/04/2026\n- two")])
        #expect(docs.count == 1)
        #expect(docs[0].pageIDs.count == 2)
    }

    @Test func backFilledDayJoinsItsEarlierDocument() {
        let docs = JournalDocument.assemble([reviewed("01/04/2026\n- a\n02/04/2026\n- b"), reviewed("01/04/2026\n- forgot this")])
        #expect(docs.map(\.kind) == [.day(JournalDate(year: 2026, month: 4, day: 1)), .day(JournalDate(year: 2026, month: 4, day: 2))])
        #expect(docs[0].text == "- a\n- forgot this")
        #expect(docs[0].pageIDs.count == 2)
    }

    @Test func monthlyAndUndatedPagesAreTheirOwnDocuments() {
        let docs = JournalDocument.assemble([
            reviewed("06/04/2026\n- Kite day"),
            reviewed("· Plan the garden\n- Read more", .monthlyReview),
            reviewed("- Ideas for the shed", .undated),
            reviewed("  and flew it high"),
        ])
        #expect(docs.map(\.kind) == [.day(JournalDate(year: 2026, month: 4, day: 6)), .monthlyReview, .undated])
        #expect(docs[0].text == "- Kite day and flew it high")
        #expect(docs[1].text == "· Plan the garden\n- Read more")
    }

    @Test func linesBeforeAnyHeadingAreKeptAsUndated() {
        let docs = JournalDocument.assemble([reviewed("- carried over\n07/04/2026\n- new day")])
        #expect(docs.map(\.kind) == [.undated, .day(JournalDate(year: 2026, month: 4, day: 7))])
        #expect(docs[0].text == "- carried over")
    }

    @Test func entriesKnowTheirPageAndLine() {
        let p1 = reviewed("01/04/2026\n- Quiet morning\n· Post the parcel")
        let p2 = reviewed("  to Vela\nx Swept the yard")
        let entries = JournalDocument.assemble([p1, p2])[0].entries
        #expect(entries.map(\.pageID) == [p1.id, p1.id, p2.id])
        #expect(entries.map(\.line) == [1, 2, 1])
    }
}
