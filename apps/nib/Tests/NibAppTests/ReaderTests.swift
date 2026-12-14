import Foundation
@testable import Nib
@testable import NibCore
import Testing

@MainActor struct ReaderTests {
    private struct TestReader: Reader {
        let name = "Synthetic"
        func read(image: URL, prompt: String, attachments: [URL]) async throws -> String { "- Collect seeds" }
    }

    @Test func retryAfterFailedOutputWriteSurvivesReopening() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg")
        try await library.store.save(page)
        let db = try Database(url: library.location.database)
        try db.execute("""
            CREATE TRIGGER reject_reading BEFORE INSERT ON reader_outputs
            BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;
            """)
        let model = try await library.open(reader: TestReader())
        if model.queue.first?.status == .waiting {
            model.retry(page.id)
            await model.readingTask?.value
        }
        #expect(model.queue.first?.status.isFailed == true)
        try db.execute("DROP TRIGGER reject_reading")
        model.retry(page.id)
        await model.readingTask?.value
        await model.flushWrites()
        #expect(model.queue.first?.status == .ready)
        let reopened = try await library.open()
        #expect(reopened.session?.parsed.text == "- Collect seeds")
    }

    @Test func failedReadyWriteKeepsThePageRetryable() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let page = PageRecord(order: 1, imageFile: "Images/one.jpg")
        try await library.store.save(page)
        try await library.store.save(ReaderOutput(pageID: page.id, role: .second, readerName: "Old", text: "- Old"))
        let db = try Database(url: library.location.database)
        try db.execute("""
            CREATE TRIGGER reject_ready BEFORE UPDATE OF status ON pages
            BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;
            """)
        let model = try await library.open(reader: TestReader())
        if model.queue.first?.status == .waiting {
            model.retry(page.id)
            await model.readingTask?.value
        }
        await model.flushWrites()
        #expect(model.queue.first?.status.isFailed == true)
        #expect(model.reviewPages.isEmpty)
        #expect(try await library.store.readerOutputs(for: page.id).count == 2)
        try db.execute("DROP TRIGGER reject_ready")
        model.retry(page.id)
        await model.readingTask?.value
        let reopened = try await library.open()
        #expect(reopened.session?.parsed.text == "- Collect seeds")
        #expect(reopened.output(page.id, .second) == nil)
    }
}
