import CoreGraphics
import Foundation
@testable import Nib
@testable import NibCore
import Testing

@MainActor struct SplitTests {
    private func spread(_ library: TestLibrary) async throws -> [PageRecord] {
        let context = try #require(CGContext(data: nil, width: 200, height: 100, bitsPerComponent: 8, bytesPerRow: 0,
                                             space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        let image = try #require(context.makeImage())
        let source = "Images/source.jpg"
        let images = ImageLibrary(location: library.location)
        try FileManager.default.createDirectory(at: library.location.images, withIntermediateDirectories: true)
        try PageImaging.jpeg(image).write(to: images.url(for: source))
        let cuts = PageImaging.split(image)
        for (i, cut) in [cuts.left, cuts.right].enumerated() {
            let page = PageRecord(order: i + 1, imageFile: "Images/source-\(i + 1).jpg", status: .toReview,
                                  sourceImage: source, splitFraction: 0.5, side: i)
            try PageImaging.jpeg(cut).write(to: images.url(for: page.imageFile))
            try await library.store.save(page)
            try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Blue\n- Map"))
            try await library.store.save(CorrectionRecord(pageID: page.id, line: 0, tokens: 0..<1, mainReading: "Blue",
                                                          final: "Red", resolution: .typedUnflagged))
            try await library.store.save(LineEdit(pageID: page.id, line: 1, before: "Map", after: "Plan"))
            try await library.store.save(Comment(anchor: .line(page: page.id, line: 1), text: "Note"))
            let box = NormalizedRect(x: 0.1, y: 0.1, width: 0.2, height: 0.2)
            try await library.store.saveWordBoxes([WordBox(text: "Map", rect: box, line: 1)], for: page.id)
            try await library.store.saveLineBoxes([1: box], for: page.id)
        }
        return try await library.store.pages()
    }

    @Test func unchangedSplitKeepsReviewWork() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let pages = try await spread(library)
        let model = try await library.open()
        let current = try #require(model.session)
        #expect(!model.canAdjustSplit(pages[0].id, to: 0.5))
        #expect(model.adjustSplit(pages[0].id, to: 0.5) == nil)
        #expect(model.adjustSplit(pages[0].id, to: .nan) == nil)
        await model.adjustSplit(pages[0].id, to: 0.50001)?.value // still the very same pixel
        #expect(model.lastSplit.isEmpty)
        #expect(model.session === current)
        #expect(try await library.store.corrections().count == 2)
    }

    @Test func undoRestoresBothPagesWithTheirEditsAndBoxes() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let pages = try await spread(library)
        let model = try await library.open()
        let images = ImageLibrary(location: library.location)
        let before = try await library.store.corrections()
        let notes = try await library.store.comments()
        let change = try #require(model.adjustSplit(pages[1].id, to: 0.6))
        await change.value
        #expect(!model.canUndoSplit) // both pages are in Prepare
        try await settle(model)
        #expect(model.lastSplit.count == 2)
        #expect(try await library.store.corrections().isEmpty)
        #expect(try await library.store.comments() == notes)
        let changed = try await library.store.pages()
        #expect(changed.map(\.splitFraction) == [0.6, 0.6])
        #expect(try changed.map { try PageImaging.load(images.url(for: $0.imageFile)).width } == [120, 80])
        let undo = try #require(model.undoSplit())
        await undo.value
        try await settle(model)
        #expect(model.lastSplit.isEmpty)
        #expect(model.queue.allSatisfy { $0.status == .ready })
        let reopened = try await library.open()
        #expect(reopened.reviewPages.map(\.id) == pages.map(\.id))
        #expect(reopened.pages.map(\.splitFraction) == [0.5, 0.5])
        #expect(try reopened.pages.map { try PageImaging.load(images.url(for: $0.imageFile)).width } == [100, 100])
        #expect(reopened.corrections == before)
        #expect(reopened.comments == notes)
        for page in pages {
            #expect(try await library.store.readerOutputs(for: page.id).count == 1)
            #expect(try await library.store.lineEdits(for: page.id).first?.after == "Plan")
            #expect(try await library.store.wordBoxes(for: page.id).count == 1)
            #expect(try await library.store.lineBoxes(for: page.id).count == 1)
        }
        #expect(try FileManager.default.contentsOfDirectory(atPath: library.location.images.path).count == 3)
    }

    @Test func failedSecondPageUpdateRollsBackBothCropsAndTheReviewSession() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let pages = try await spread(library)
        let model = try await library.open()
        let current = try #require(model.session)
        let db = try Database(url: library.location.database)
        try db.execute("""
            CREATE TRIGGER reject_right BEFORE UPDATE ON pages WHEN OLD.side = 1
            BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;
            """)
        await model.adjustSplit(pages[0].id, to: 0.6)?.value
        #expect(model.error != nil)
        #expect(model.lastSplit.isEmpty)
        #expect(model.session === current)
        #expect(model.pages == pages)
        #expect(try await library.store.pages() == pages)
        #expect(try await library.store.corrections().count == 2)
        #expect(try await library.store.comments().count == 2)
        #expect(try FileManager.default.contentsOfDirectory(atPath: library.location.images.path).count == 3)
        for page in pages {
            #expect(try PageImaging.load(ImageLibrary(location: library.location).url(for: page.imageFile)).width == 100)
        }
        model.error = nil
        await model.readAgain(pages[1].id)?.value
        #expect(model.error != nil)
        #expect(model.queue.isEmpty)
        #expect(try await library.store.corrections().count == 2)
    }

    @Test func adjustingTheSplitPreservesAPendingNote() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let pages = try await spread(library)
        let model = try await library.open()
        let session = try #require(model.session)
        session.commentingLine = 0
        session.commentDraft = "Keep this note"
        await model.adjustSplit(pages[0].id, to: 0.6)?.value
        await model.readingTask?.value
        #expect(try await library.store.comments().contains { $0.text == "Keep this note" })
    }

    @Test func splitUpdatesTheOriginalNoteAndMovingAPageInvalidatesUndo() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let pages = try await spread(library)
        let other = try await library.store.createNotebook(name: "Travel")
        let model = try await library.open()
        let note = try #require(model.comments(page: pages[0].id, line: 1).first)
        model.editComment(note)
        model.session?.commentDraft = "Revised"
        await model.adjustSplit(pages[0].id, to: 0.6)?.value
        await model.readingTask?.value
        let saved = try await library.store.comments()
        #expect(saved.count == 2)
        #expect(saved.first { $0.id == note.id }?.text == "Revised")
        #expect(!model.lastSplit.isEmpty)

        model.movePage(try #require(model.page(pages[1].id)), to: other)
        await model.flushWrites()
        #expect(model.page(pages[1].id)?.notebookID == other.id)
        #expect(model.lastSplit.isEmpty)
        #expect(model.undoSplit() == nil)
        #expect(!model.canAdjustSplit(pages[0].id))
    }

    @Test func adjustingPreparesBothPagesAgainAndUndoRendersTheOldStepsOnTheRecutCrop() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        var pages = try await spread(library)
        let steps = [PrepStep(.evenLight(0.4), why: "Shadow")]
        for i in pages.indices {
            pages[i].prep = try AppModel.prepared(crop: pages[i].imageFile, steps: steps, outcome: .done("Legible"), images: library.images)
            try await library.store.save(pages[i])
        }
        let reader = ScriptedReader([#"{"tool":"sharpen","amount":0.3,"why":"Soft"}"#, #"{"tool":"done","why":"Crisp"}"#])
        let model = try await library.open(reader: reader)
        await model.adjustSplit(pages[0].id, to: 0.6)?.value
        try await settle(model)
        let adjusted = try await library.store.pages()
        #expect(await reader.prepareCalls == 4)
        #expect(adjusted.map { $0.prep?.steps.filter { $0.why != nil }.map(\.tool) } == [[.sharpen(0.3)], [.sharpen(0.3)]])
        for page in adjusted { #expect(try library.exists(page.prep?.file)) }
        for page in pages { #expect(!(try library.exists(page.prep?.file))) }

        await model.undoSplit()?.value
        try await settle(model)
        let restored = try await library.store.pages()
        #expect(restored.map { $0.prep?.steps } == [steps, steps])
        #expect(restored.map { $0.prep?.outcome } == [.done("Legible"), .done("Legible")])
        for page in restored { #expect(try library.exists(page.prep?.file)) }
        for page in adjusted { #expect(!(try library.exists(page.prep?.file))) }
        #expect(model.pages.map(\.prep) == restored.map(\.prep))
        #expect(try await library.store.wordBoxes(for: pages[0].id).count == 1)
        #expect(await reader.prepareCalls == 4)
    }

    @Test func undoSplitWaitsForPrepareAndKeepsARetakeHeld() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        var pages = try await spread(library)
        let held = PagePrep(file: nil, steps: [], outcome: .retake("Finger over the page"))
        for i in pages.indices {
            pages[i].status = .queued
            pages[i].transcript = nil
            pages[i].prep = held
            try await library.store.save(pages[i])
        }
        let reader = ScriptedReader([#"{"tool":"done","why":"Legible"}"#], holdPrepare: true)
        let model = try await library.open(reader: reader)
        let ids = Set(pages.map(\.id))
        #expect(model.queue.filter { ids.contains($0.id) }.allSatisfy { $0.status == .held })
        await model.adjustSplit(pages[0].id, to: 0.6)?.value
        try await waitUntil { await reader.waiting == 1 }
        #expect(!model.canUndoSplit)
        #expect(model.undoSplit() == nil)
        await reader.release()
        try await settle(model)
        #expect(model.canUndoSplit)

        await model.undoSplit()?.value
        try await settle(model)
        #expect(model.queue.filter { ids.contains($0.id) }.map(\.status) == [.held, .held])
        #expect(try await library.store.pages().map(\.prep) == [held, held])
    }

    private actor DelayedReader: Reader {
        nonisolated let name = "Delayed"
        private var reply: CheckedContinuation<String, Never>?
        var started: Bool { reply != nil }
        func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
            if prompt.hasPrefix("You are preparing") { return #"{"tool":"done","why":"Legible"}"# }
            return await withCheckedContinuation { reply = $0 }
        }
        func finish() { reply?.resume(returning: "- Late result") }
    }

    @Test(.timeLimit(.minutes(1))) func lateReaderCannotOverwriteUndo() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let pages = try await spread(library)
        let delayed = DelayedReader()
        let model = try await library.open(reader: delayed)
        await model.adjustSplit(pages[0].id, to: 0.6)?.value
        await model.prepareTask?.value
        if model.queue.first?.status == .waiting { model.retry(pages[0].id) }
        while !(await delayed.started) { try Task.checkCancellation(); await Task.yield() }
        await model.undoSplit()?.value
        await delayed.finish()
        await model.readingTask?.value
        let reopened = try await library.open()
        #expect(reopened.reviewPages.count == 2)
        #expect(reopened.corrections.count == 2)
        for page in pages { #expect(reopened.output(page.id, .main)?.readerName == "A") }
    }
}
