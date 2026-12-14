import Foundation
@testable import Nib
import NibCore
import Testing

@MainActor struct ReviewTests {
    @Test func doneRequiresExplicitReviewAndKeepsTheDraft() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .toReview)
        try await library.store.save(page)
        try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Buy blue paint\n- Pack apples"))
        try await library.store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "- Buy red paint\n- Pack pears"))
        let model = try await library.open()
        let session = try #require(model.session)
        let first = try #require(session.open.first)
        model.pick(first)
        session.draft = "green"
        model.done()
        await model.flushWrites()
        #expect(model.session === session)
        #expect(session.open.count == 2)
        #expect(session.draft == "green")
        #expect(try await library.store.corrections().isEmpty)
        #expect(try await library.store.pages().first?.status == .toReview)

        model.acceptAll()
        model.done()
        await model.flushWrites()
        let saved = try await library.store.pages().first
        #expect(saved?.status == .reviewed)
        #expect(saved?.transcript == "- Buy green paint\n- Pack apples")
        #expect(try await library.store.corrections().map(\.resolution) == [.typed, .acceptAll])
    }

    @Test func acceptAllLeavesAnUnchangedPlainWordIntact() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .toReview)
        try await library.store.save(page)
        try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Buy blue paint"))
        try await library.store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "- Buy red paint"))
        let model = try await library.open()
        let session = try #require(model.session)
        model.openWord(line: 0, index: 0)
        #expect(session.word?.text == "Buy")
        model.acceptAll()
        #expect(session.word == nil)
        model.done()
        await model.flushWrites()
        #expect(try await library.store.pages().first?.transcript == "- Buy blue paint")
        #expect(try await library.store.corrections().map(\.resolution) == [.acceptAll])
    }

    @Test func aDisputedMarkOnAHeadingCanBeReviewed() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .toReview)
        try await library.store.save(page)
        try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "03/11/2026"))
        try await library.store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "- 03/11/2026"))
        let model = try await library.open()
        let session = try #require(model.session)
        #expect(session.parsed.lines.first?.kind == .heading)
        #expect(session.hasMarkSlot(line: 0))
        let mark = try #require(session.markDoubt(line: 0))
        #expect(!session.canFinishOrSaveNote)
        model.pick(mark)
        model.acceptSecond()
        #expect(session.marksText(0) == "-")
        #expect(session.canFinishOrSaveNote)
        await model.flushWrites()
    }

    @Test func savedLineEditsSupersedeNewWordFlagsOnTheOldText() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .toReview)
        try await library.store.save(page)
        try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Blue Hill"))
        try await library.store.save(LineEdit(pageID: page.id, line: 0, before: "Blue Hill", after: "Visit the park"))
        try await library.store.save(GlossaryEntry(term: "Blue Hall", kind: .project, misreads: ["Blue Hill"]))
        let model = try await library.open()
        let session = try #require(model.session)
        #expect(!session.doubts.isEmpty)
        #expect(session.open.isEmpty)
        model.done()
        await model.flushWrites()
        #expect(try await library.store.pages().first?.transcript == "- Visit the park")
        #expect(try await library.store.corrections().isEmpty)
    }

    @Test func acceptAllStopsWhenTheCurrentMarkEditIsInvalid() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .toReview)
        try await library.store.save(page)
        try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- 03/11/2026"))
        try await library.store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "· 03/11/2026"))
        let model = try await library.open()
        let session = try #require(model.session)
        let mark = try #require(session.markDoubt(line: 0))
        model.pick(mark)
        session.draft = ""
        #expect(!session.canUseMark("", line: 0, profile: model.profile))
        model.acceptAll()
        await model.flushWrites()
        #expect(session.selected == mark.id)
        #expect(session.isOpen(mark))
        #expect(try await library.store.corrections().isEmpty)
    }
}
