import Foundation
@testable import Nib
import NibCore
import Testing

@MainActor struct MergedReviewTests {
    @Test func aTypedCorrectionMadeBeforePhraseExpansionSurvivesReopening() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg", status: .toReview)
        try await library.store.save(page)
        try await library.store.save(GlossaryEntry(term: "Blue Hall", kind: .project, misreads: ["Blue Hill"]))
        try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Visit Blue Hill today"))
        try await library.store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "- Visit Blue Mill today"))
        var answer = CorrectionRecord(pageID: page.id, line: 0, tokens: 1..<3, mainReading: "Blue Hill",
                                      secondReading: "Mill", final: "Blue Bay", resolution: .typed)
        try await library.store.save(answer)
        let model = try await library.open()
        let session = try #require(model.session)
        #expect(session.open.isEmpty)
        #expect(session.settled.values.first?.final == "Blue Bay")

        // A previous choice of the incomplete alternative must still be reviewed.
        answer.resolution = .choseSecond
        answer.final = "Mill"
        try await library.store.save(answer)
        let reopened = try await library.open()
        let doubt = try #require(reopened.session?.open.first)
        #expect(doubt.second == "Blue Mill")
        reopened.pick(doubt)
        reopened.acceptSecond()
        reopened.done()
        await reopened.flushWrites()
        #expect(try await library.store.pages().first?.transcript == "- Visit Blue Mill today")
    }
}
