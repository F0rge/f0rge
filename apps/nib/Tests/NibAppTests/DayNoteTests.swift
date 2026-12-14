import Foundation
@testable import Nib
import NibCore
import Testing

@MainActor struct DayNoteTests {
    @Test func sameDateInTwoNotebooksKeepsNotesSeparateAfterReopening() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let other = try await library.store.createNotebook(name: "Travel")
        let first = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .reviewed, transcript: "03/11/2026")
        let second = PageRecord(notebookID: other.id, order: 2, imageFile: "Images/two.jpg", status: .reviewed, transcript: "03/11/2026")
        try await library.store.save(first)
        try await library.store.save(second)
        let model = try await library.open()
        model.section = .days
        let firstDay = try #require(model.days.first { $0.pageIDs == [first.id] })
        let secondDay = try #require(model.days.first { $0.pageIDs == [second.id] })
        model.selectedDayID = secondDay.id
        model.startJournalNote()
        model.journalNoteText = "Check the ferry"
        model.saveJournalNote()
        await model.flushWrites()

        let reopened = try await library.open()
        #expect(reopened.comments(for: firstDay).isEmpty)
        #expect(reopened.comments(for: secondDay).map(\.text) == ["Check the ferry"])
    }

    @Test func freeflowKeepsTheDraftWithItsDayAndIgnoresPassagesInAnotherNotebook() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let travel = try await library.store.createNotebook(name: "Travel")
        let first = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .reviewed, transcript: "03/11/2026\n- Walk\n04/11/2026")
        let second = PageRecord(notebookID: travel.id, order: 2, imageFile: "Images/two.jpg", status: .reviewed, transcript: "03/11/2026")
        try await library.store.save(first)
        try await library.store.save(second)
        let model = try await library.open()
        model.section = .days
        model.setJournalMode(.freeflow)
        let date = JournalDate(year: 2026, month: 11, day: 3)
        let heading = Comment.Anchor.day(date, notebookID: Notebook.defaultID)
        let owner = try #require(model.days.first { model.dayAnchor(for: $0) == heading })
        let other = try #require(model.days.first { $0.pageIDs == [second.id] })
        model.selectedDayID = other.id

        for anchor in [heading, .line(page: first.id, line: 0)] {
            model.journalPassage = anchor
            model.startJournalNote()
            #expect(model.journalNoteDraft?.anchor == anchor)
            let editors = model.days.filter { model.headingNoteAnchors(for: $0, notes: []).contains(anchor) }
            #expect(editors == [owner])
            model.finishJournalNote()
        }
        model.journalPassage = heading
        model.section = .notebook(travel)
        #expect(model.journalNoteAnchor == .day(date, notebookID: travel.id))
    }
}
