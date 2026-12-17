import CoreGraphics
import Foundation
@testable import Nib
@testable import NibCore
import Testing

// Serialized: each test imports through Vision, which blocks a cooperative thread; a dozen at once starve the pool.
@MainActor @Suite(.serialized) struct PrepareTests {
    private static let twoRounds = [#"{"tool":"even_light","strength":0.5,"why":"Shadow"}"#, #"{"tool":"ink_contrast","amount":0.3,"why":"Faint"}"#,
                                    #"{"tool":"done","why":"Legible"}"#]
    private static let retake = [#"{"tool":"retake","why":"Finger over the page"}"#]

    /// A photo imported the way Import does it (cut, Prepare, then Read when Read on import is on): the model and its page.
    private func imported(_ library: TestLibrary, _ reader: ScriptedReader, prepareWithAI: Bool = true) async throws -> (AppModel, PageRecord) {
        let model = try await library.open(reader: reader, prepareWithAI: prepareWithAI)
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        model.importFiles([photo])
        try await settle(model)
        return (model, try #require(model.pages.first))
    }

    /// The page read, whatever Read on import says.
    private func read(_ page: PageRecord, _ model: AppModel) async throws {
        if model.queue.first(where: { $0.id == page.id })?.status == .waiting { model.retry(page.id) }
        try await settle(model)
        try #require(model.page(page.id)?.status == .toReview)
    }

    @Test func aPageIsReadOnlyOnceItsPrepIsSavedAndReadersGetThePreparedFile() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader([#"{"tool":"even_light","strength":0.5,"why":"Shadow"}"#, #"{"tool":"done","why":"Legible"}"#])
        let (model, page) = try await imported(library, reader)
        try await read(page, model)
        let prep = try #require(try await library.store.pages().first?.prep)
        #expect(prep.steps.filter { $0.why != nil }.map(\.tool) == [.evenLight(0.5)])
        #expect(prep.outcome == .done("Legible"))
        #expect(prep.rounds == 2)
        #expect(await reader.readImages == [(try #require(prep.file) as NSString).lastPathComponent])
        #expect(try library.exists(prep.file))
    }

    @Test func withPrepareWithAIOffTheModelIsNeverAskedAndNothingAppliedReadsAsShot() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds)
        let (model, page) = try await imported(library, reader, prepareWithAI: false)
        try await read(page, model)
        #expect(await reader.prepareCalls == 0)
        let prep = try #require(model.page(page.id)?.prep)
        #expect(prep == PagePrep(file: nil, steps: [], outcome: nil))
        #expect(prep.rowText == "As shot")
        #expect(await reader.readImages == [(page.imageFile as NSString).lastPathComponent])
    }

    @Test func aRetakeHoldsThePageAcrossLaunchesUntilReadAnyway() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.retake)
        let (model, page) = try await imported(library, reader)
        #expect(model.queue.first?.status == .held)
        #expect(model.page(page.id)?.prep?.retakeReason == "Finger over the page")
        #expect(await reader.readImages.isEmpty)

        let reopened = try await library.open(reader: reader)
        #expect(reopened.queue.first?.status == .held)
        #expect(await reader.readImages.isEmpty)
        reopened.retry(page.id)
        try await settle(reopened)
        #expect(await reader.readImages.count == 1)
        #expect(reopened.page(page.id)?.status == .toReview)

        // Read Again reads it: the retake was already overruled. It keeps the prepared copy on disk.
        await reopened.readAgain(page.id)?.value
        try await settle(reopened)
        #expect(await reader.readImages.count == 2)
        #expect(reopened.queue.first?.status == .ready)
    }

    @Test func readAgainKeepsThePreparedFile() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds)
        let (model, page) = try await imported(library, reader)
        try await read(page, model)
        let prep = try #require(model.page(page.id)?.prep)
        await model.readAgain(page.id)?.value
        try await settle(model)
        #expect(model.page(page.id)?.prep == prep)
        #expect(try library.exists(prep.file))
        #expect(await reader.readImages == Array(repeating: (try #require(prep.file) as NSString).lastPathComponent, count: 2))
        #expect(await reader.prepareCalls == 3)
    }

    @Test func useAsShotOnAPageAlreadyReadWaitsForConfirmationThenDropsItsReadingAndItsPreparedFile() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds)
        let (model, page) = try await imported(library, reader)
        try await read(page, model)
        let prep = try #require(model.page(page.id)?.prep)

        #expect(model.useAsShot(page.id, confirmed: false) == nil)
        #expect(model.page(page.id)?.prep == prep)
        #expect(model.output(page.id, .main) != nil)

        await model.useAsShot(page.id, confirmed: true)?.value
        try await settle(model)
        let asShot = PagePrep(file: nil, steps: [], outcome: nil)
        #expect(model.page(page.id)?.prep == asShot)
        #expect(try await library.store.pages().first?.prep == asShot)
        #expect(!(try library.exists(prep.file)))
        #expect(await reader.readImages.last == (page.imageFile as NSString).lastPathComponent)
        #expect(await reader.readImages.count == 2)
        #expect(model.earlierUnprepared.isEmpty)
    }

    @Test func undoLastRoundOnAnUnreadPageKeepsTheVerdictAndChangesAtOnce() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader([#"{"tool":"even_light","strength":0.5,"why":"Shadow"}"#, #"{"tool":"retake","why":"Blurred"}"#])
        let (model, page) = try await imported(library, reader)
        let before = try #require(model.page(page.id)?.prep)
        await model.undoLastRound(page.id, confirmed: false)?.value
        let after = try #require(model.page(page.id)?.prep)
        #expect(!after.hasAIStep)
        #expect(after.outcome == .retake("Blurred"))
        #expect(model.queue.first?.status == .held)
        #expect(try await library.store.pages().first?.prep == after)
        #expect(!(try library.exists(before.file)))
    }

    @Test func undoLastRoundOnAPageAlreadyReadWaitsForConfirmationThenReadsItAfresh() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds)
        let (model, page) = try await imported(library, reader)
        try await read(page, model)
        let before = try #require(model.page(page.id)?.prep)

        #expect(model.undoLastRound(page.id, confirmed: false) == nil)
        #expect(model.page(page.id)?.prep == before)

        await model.undoLastRound(page.id, confirmed: true)?.value
        try await settle(model)
        let after = try #require(model.page(page.id)?.prep)
        #expect(after.steps.filter { $0.why != nil }.map(\.tool) == [.evenLight(0.5)])
        #expect(after.outcome == .done("Legible"))
        #expect(try library.exists(after.file))
        #expect(!(try library.exists(before.file)))
        #expect(await reader.readImages.last == (try #require(after.file) as NSString).lastPathComponent)
        #expect(await reader.prepareCalls == 3)
    }

    @Test func prepareAgainOnAnUnreadPageNeedsNoConfirmation() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.retake, then: [Self.twoRounds])
        let (model, page) = try await imported(library, reader)
        let held = try #require(model.page(page.id)?.prep)
        await model.prepareAgain([page.id], confirmed: false)?.value
        try await settle(model)
        #expect(await reader.prepareCalls == 4)
        #expect(model.page(page.id)?.prep?.outcome == .done("Legible"))
        #expect(model.page(page.id)?.prep != held)
        #expect(await reader.readImages.count == (model.readOnImport ? 1 : 0))
    }

    @Test func prepareAgainOnAPageAlreadyReadDropsItsReadingOnlyWhenConfirmed() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds)
        let (model, page) = try await imported(library, reader)
        try await read(page, model)
        let before = try #require(model.page(page.id)?.prep)
        try await library.store.save(CorrectionRecord(pageID: page.id, line: 0, tokens: 0..<1, mainReading: "Collect", final: "Correct", resolution: .typed))

        #expect(model.prepareAgain([page.id], confirmed: false) == nil)
        #expect(model.page(page.id)?.prep == before)

        await model.prepareAgain([page.id], confirmed: true)?.value
        try await settle(model)
        #expect(await reader.prepareCalls == 6)
        #expect(try await library.store.corrections().isEmpty)
        #expect(!(try library.exists(before.file)))
        #expect(model.page(page.id)?.prep?.file != before.file)
        #expect(model.page(page.id)?.status == .toReview)
        #expect(await reader.readImages.count == 2)
    }

    @Test func nothingChangesWhileThePageIsBeingRead() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds, holdReads: true)
        let model = try await library.open(reader: reader)
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        model.importFiles([photo])
        try await waitUntil { await reader.waiting == 1 || model.queue.first?.status == .waiting }
        let page = try #require(model.pages.first)
        if model.queue.first?.status == .waiting { model.retry(page.id) }
        try await waitUntil { await reader.waiting == 1 }
        let prep = try #require(model.page(page.id)?.prep)

        #expect(model.queue.first?.status == .reading)
        #expect(!model.canChangePrep(page.id))
        #expect(model.useAsShot(page.id, confirmed: true) == nil)
        #expect(model.undoLastRound(page.id, confirmed: true) == nil)
        #expect(model.prepareAgain([page.id], confirmed: true) == nil)
        #expect(model.page(page.id)?.prep == prep)
        #expect(try library.exists(prep.file))
        await reader.release()
        try await settle(model)
    }

    @Test func reviewedPagesNeverChange() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        try FileManager.default.createDirectory(at: library.location.images, withIntermediateDirectories: true)
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        try FileManager.default.copyItem(at: photo, to: library.images.url(for: "Images/crop.jpg"))
        let steps = [PrepStep(.evenLight(0.4), why: "Shadow")]
        let prep = try AppModel.prepared(crop: "Images/crop.jpg", steps: steps, outcome: .done("Legible"), images: library.images)
        let page = PageRecord(order: 1, imageFile: "Images/crop.jpg", status: .reviewed, transcript: "- Walk", prep: prep)
        let bare = PageRecord(order: 2, imageFile: "Images/crop.jpg", status: .reviewed, transcript: "- Run")
        try await library.store.save(page)
        try await library.store.save(bare)
        let model = try await library.open(reader: ScriptedReader(Self.twoRounds))

        #expect(!model.canChangePrep(page.id))
        #expect(model.useAsShot(page.id, confirmed: true) == nil)
        #expect(model.undoLastRound(page.id, confirmed: true) == nil)
        #expect(model.prepareAgain([page.id, bare.id], confirmed: true) == nil)
        #expect(model.earlierUnprepared.isEmpty)
        #expect(try await library.store.pages() == [page, bare])
        #expect(try library.exists(prep.file))
    }

    @Test func removingAPageWhileItIsPreparedStopsTheModelCalls() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.twoRounds, holdPrepare: true)
        let model = try await library.open(reader: reader)
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        model.importFiles([photo])
        try await waitUntil { await reader.waiting == 1 }
        let page = try #require(model.pages.first)
        model.removePage(page.id)
        await model.flushWrites()
        await reader.release()
        try await settle(model)

        #expect(await reader.prepareCalls == 1)
        #expect(model.pages.isEmpty)
        #expect(try await library.store.pages().isEmpty)
        #expect(model.accounts.isEmpty)
        #expect((try? FileManager.default.contentsOfDirectory(atPath: library.location.images.path)) ?? [] == [])
    }

    @Test func earlierPagesLeaveOutPreparedAsShotFixedAndEditedPages() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let asShot = PagePrep(file: nil, steps: [], outcome: nil)
        let never = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .toReview)
        let chosen = PageRecord(order: 2, imageFile: "Images/b.jpg", status: .toReview, prep: asShot)
        let fixed = PageRecord(order: 3, imageFile: "Images/c.jpg", status: .toReview)
        let edited = PageRecord(order: 4, imageFile: "Images/d.jpg", status: .toReview)
        let reviewed = PageRecord(order: 5, imageFile: "Images/e.jpg", status: .reviewed, transcript: "- Walk")
        let unread = PageRecord(order: 6, imageFile: "Images/f.jpg", prep: asShot)
        for page in [never, chosen, fixed, edited, reviewed, unread] {
            try await library.store.save(page)
            if page.status == .toReview { try await library.store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Map")) }
        }
        try await library.store.save(CorrectionRecord(pageID: fixed.id, line: 0, tokens: 0..<1, mainReading: "Map", final: "Plan", resolution: .typed))
        try await library.store.save(LineEdit(pageID: edited.id, line: 0, before: "Map", after: "Map"))
        let model = try await library.open(prepareWithAI: false)
        #expect(model.earlierUnprepared == [never.id])
    }

    // MARK: Retake

    private func status(_ model: AppModel, _ id: PageID) -> ImportItem.Status? {
        model.queue.first(where: { $0.id == id })?.status
    }

    /// A held page in its own notebook with a line note, as an earlier retake verdict leaves it.
    private func heldPage(_ library: TestLibrary, _ reader: ScriptedReader) async throws -> (AppModel, PageRecord) {
        let (model, page) = try await imported(library, reader)
        try #require(model.queue.first?.status == .held)
        try await library.store.save(Comment(anchor: .line(page: page.id, line: 0), text: "Check the date"))
        let reopened = try await library.open(reader: reader)
        try #require(reopened.queue.first?.status == .held)
        return (reopened, try #require(reopened.page(page.id)))
    }

    /// The iPhone delivering `photo` after Retake with iPhone (the menu itself needs the app), clicked at `asked`.
    private func deliver(_ photo: URL, to model: AppModel, retaking id: PageID?, asked: Date = .now) async throws {
        model.retakePageID = id
        model.retakeAsked = asked
        await model.importProviders([try #require(NSItemProvider(contentsOf: photo))]).value
        try await settle(model)
    }

    @Test func aRetakeReplacesTheHeldPageInPlace() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.retake, then: [Self.twoRounds])
        let (model, held) = try await heldPage(library, reader)
        let photo = try library.photo(width: 70, height: 100)
        defer { try? FileManager.default.removeItem(at: photo) }
        try await deliver(photo, to: model, retaking: held.id)

        let page = try #require(model.pages.first)
        #expect(model.pages.count == 1)
        #expect(page.id == held.id)
        #expect(page.order == held.order)
        #expect(page.notebookID == held.notebookID)
        #expect(page.imageFile != held.imageFile)
        #expect(page.sourceImage != held.sourceImage)
        #expect(page.prep?.outcome == .done("Legible"))
        #expect(try await library.store.pages() == model.pages)
        #expect(try await library.store.comments().map(\.anchor) == [.line(page: held.id, line: 0)])
        #expect(!(try library.exists(held.imageFile)))
        #expect(!(try library.exists(held.sourceImage)))
        #expect(model.queue.allSatisfy { $0.id == held.id })
        #expect(model.retakePageID == nil)
    }

    @Test func aRetakeSpreadIsAddedAsNewPagesAndTheHeldPageStays() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.retake, then: [Self.twoRounds])
        let (model, held) = try await heldPage(library, reader)
        let photo = try library.photo(width: 240, height: 100)
        defer { try? FileManager.default.removeItem(at: photo) }
        try await deliver(photo, to: model, retaking: held.id)

        #expect(model.pages.count == 3)
        #expect(model.page(held.id) == held)
        #expect(status(model, held.id) == .held)
        #expect(model.retakeNote != nil)
        #expect(try library.exists(held.imageFile))
    }

    @Test func anotherImportOrAnyChangeToThePageDropsAPendingRetake() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader(Self.retake)
        let (model, held) = try await heldPage(library, reader)
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }

        // Choose Photos… / ⌘O, Add Pages, and Prepare Again on the held page.
        for entry in [{ model.showImporter = true }, { model.addPages() }, { _ = model.prepareAgain([held.id], confirmed: false) }] {
            model.retakePageID = held.id
            entry()
            #expect(model.retakePageID == nil)
            model.showImporter = false
            try await settle(model)
        }
        // A drop, then the iPhone: the photo is a new page and the held page keeps its own.
        model.retakePageID = held.id
        model.importFiles([photo])
        #expect(model.retakePageID == nil)
        try await settle(model)
        try await deliver(photo, to: model, retaking: model.retakePageID)
        #expect(model.pages.count == 3)
        #expect(model.page(held.id)?.imageFile == held.imageFile)
        #expect(status(model, held.id) == .held)
        // Read Anyway.
        model.retakePageID = held.id
        model.retry(held.id)
        #expect(model.retakePageID == nil)
        try await settle(model)
    }

    @Test func aRetakeDropsWhatWasReadFromTheHeldPhotoWhenItReplacesIt() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let (_, held) = try await heldPage(library, ScriptedReader(Self.retake))
        // An old reading of the held photo (as a build before this fix could leave), then the retake arrives; its Prepare
        // waits, so this is the store as a quit right after the replacement would leave it.
        let reader = ScriptedReader([#"{"tool":"done","why":"Legible"}"#], holdPrepare: true)
        try await library.store.save(ReaderOutput(pageID: held.id, role: .main, readerName: reader.name, text: "- Old photo"))
        let model = try await library.open(reader: reader)
        try #require(model.output(held.id, .main) != nil)
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        model.retakePageID = held.id
        await model.importProviders([try #require(NSItemProvider(contentsOf: photo))]).value
        try await waitUntil { await reader.waiting == 1 }
        #expect(model.page(held.id)?.imageFile != held.imageFile)
        #expect(model.output(held.id, .main) == nil)
        #expect(try await library.store.readerOutputs(for: held.id).isEmpty)
        await reader.release()
        try await settle(model)
    }

    @Test func aRetakeOlderThanItsWindowIsAnOrdinaryImport() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let (model, held) = try await heldPage(library, ScriptedReader(Self.retake))
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        // File › Import from iPhone long after the Retake menu was dismissed.
        try await deliver(photo, to: model, retaking: held.id, asked: .now.addingTimeInterval(-AppModel.retakeWindow - 1))
        #expect(model.pages.count == 2)
        #expect(model.page(held.id) == held)
        #expect(status(model, held.id) == .held)
    }

    @Test func readAnywayAndPrepChangesWaitWhileTheRetakeIsCut() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let (model, held) = try await heldPage(library, ScriptedReader(Self.retake))
        model.retakeArriving = held.id
        model.retry(held.id)
        #expect(status(model, held.id) == .held)
        #expect(!model.canChangePrep(held.id))
        #expect(model.prepareAgain([held.id], confirmed: true) == nil)
        model.retakeArriving = nil
        #expect(model.canChangePrep(held.id))
    }

    @Test func aNewImageDropsWhatOneReaderAlreadyReadFromTheOldOne() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let done = [#"{"tool":"done","why":"Legible"}"#]
        let main = ScriptedReader(done, then: [Self.retake, done])
        let model = try await library.open(reader: main, second: FlakyReader(failures: 1))
        let photo = try library.photo()
        defer { try? FileManager.default.removeItem(at: photo) }
        model.importFiles([photo])
        try await settle(model)
        let page = try #require(model.pages.first)
        if status(model, page.id) == .waiting { model.retry(page.id); try await settle(model) }
        // The second reader failed: the main reading of the old image is kept for a retry.
        try #require(status(model, page.id)?.isFailed == true)
        try #require(model.output(page.id, .main) != nil)

        await model.prepareAgain([page.id], confirmed: false)?.value
        try await settle(model)
        #expect(status(model, page.id) == .held)
        #expect(model.output(page.id, .main) == nil)
        #expect(try await library.store.readerOutputs(for: page.id).isEmpty)

        try await deliver(photo, to: model, retaking: page.id)
        if status(model, page.id) == .waiting { model.retry(page.id); try await settle(model) }
        let now = try #require(model.page(page.id))
        #expect(now.status == .toReview)
        #expect(await main.readImages.count == 2)
        #expect(await main.readImages.last == (now.readFile as NSString).lastPathComponent)
    }

    @Test func theSummaryNamesWhatTheStepsLeftOn() {
        let quad = Quad(topLeft: .init(x: 0.1, y: 0.1), topRight: .init(x: 0.9, y: 0.1),
                        bottomRight: .init(x: 0.9, y: 0.9), bottomLeft: .init(x: 0.1, y: 0.9))
        let prep = PagePrep(file: "Images/p.jpg", steps: [PrepStep(.inkContrast(0.3), why: "Faint"), PrepStep(.corners(quad)),
                                                           PrepStep(.evenLight(0.5), why: "Shadow"), PrepStep(.evenLight(0), why: "Too flat")])
        #expect(prep.summary == "Cropped to the page, ink darkened.")
        #expect(prep.roundsText == "Prepared in 3 rounds")
        #expect(prep.rowText == "Prepared in 3 rounds")
        #expect(PagePrep(file: "Images/p.jpg", steps: [PrepStep(.corners(quad))]).roundsText == "Prepared")
        #expect(PagePrep(file: nil, steps: [], outcome: .done("Legible")).rowText == "As shot")
        #expect(PagePrep(file: "Images/p.jpg", steps: []).summary == nil)
    }
}
