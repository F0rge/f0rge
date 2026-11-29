import Foundation
import JournalCore
import Testing

@Suite struct DaysTests {
    let profile = JournalProfile.default
    func reviewed(_ s: String, _ type: PageType = .daily) -> ReviewedPage {
        ReviewedPage(id: UUID(), type: type, page: ParsedPage(parsing: s, profile: profile))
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

@Suite struct TaskTests {
    let profile = JournalProfile.default

    @Test func migratedTasksAreLinkedAndCounted() {
        func page(_ s: String) -> ReviewedPage { ReviewedPage(id: UUID(), type: .daily, page: ParsedPage(parsing: s, profile: profile)) }
        let docs = JournalDocument.assemble([
            page("10/05/2026\n> Renew the boat licence\n· Buy rope\nx Oil the hinges"),
            page("11/05/2026\n> Renew boat licence\n- just a note"),
            page("12/05/2026\n· Renew the boat licence today\nx Buy rope"),
        ])
        let tasks = TrackedTask.derive(from: docs, profile: profile)

        let licence = tasks[0]
        #expect(licence.occurrences.map(\.date?.day) == [10, 11, 12])
        #expect(licence.timesMoved == 2)
        #expect(licence.state == .open)

        // Only moved or scheduled tasks link forward, so an open task done later is two entries.
        #expect(tasks.filter { $0.text == "Buy rope" }.map(\.state) == [.open, .done])
        #expect(tasks.first { $0.text == "Oil the hinges" }?.timesMoved == 0)
        #expect(tasks.count == 4)
    }
}
