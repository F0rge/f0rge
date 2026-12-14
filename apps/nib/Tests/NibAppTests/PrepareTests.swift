import CoreGraphics
import Foundation
@testable import Nib
@testable import NibCore
import Testing

@MainActor struct PrepareTests {
    /// Answers Prepare rounds from a script, and reads with plain text, noting the image each read got.
    private actor ScriptedReader: Reader {
        nonisolated let name = "Scripted"
        let script: [String]
        var readImages: [String] = []

        init(_ script: [String]) { self.script = script }

        func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
            if prompt.hasPrefix("You are preparing") {
                let round = prompt.firstMatch(of: /This is round (\d+) of/).flatMap { Int($0.1) } ?? 1
                return script[min(round, script.count) - 1]
            }
            readImages.append(image.lastPathComponent)
            return "- Collect seeds"
        }
    }

    /// A flat grey photo imported the way Import does it (cut, Prepare, then Read): the model and its one page.
    private func imported(_ library: TestLibrary, _ reader: ScriptedReader) async throws -> (AppModel, PageRecord) {
        let model = try await library.open(reader: reader)
        try #require(model.prepareWithAI, "Prepare with AI is off in this test process's defaults")
        let context = try #require(CGContext(data: nil, width: 60, height: 90, bitsPerComponent: 8, bytesPerRow: 0,
                                             space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(gray: 0.9, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: 60, height: 90))
        let photo = library.location.folder.deletingLastPathComponent().appending(path: "\(UUID().uuidString).jpg")
        try PageImaging.jpeg(try #require(context.makeImage())).write(to: photo)
        defer { try? FileManager.default.removeItem(at: photo) }
        model.importFiles([photo])
        await settle(model)
        return (model, try #require(model.pages.first))
    }

    /// Waits for the cut, Prepare and reading loops to finish.
    private func settle(_ model: AppModel) async {
        for _ in 0..<1000 where model.cuttingID != nil || model.prepareTask != nil || model.readingTask != nil {
            try? await Task.sleep(for: .milliseconds(10))
        }
    }

    private func read(_ page: PageRecord, _ model: AppModel) async {
        if model.queue.first?.status == .waiting { model.retry(page.id) }
        await model.readingTask?.value
    }

    @Test func aPageIsReadOnlyOnceItsPrepIsSavedAndReadersGetThePreparedFile() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader([#"{"tool":"even_light","strength":0.5,"why":"Shadow"}"#, #"{"tool":"done","why":"Legible"}"#])
        let (model, page) = try await imported(library, reader)
        await read(page, model)
        let prep = try #require(try await library.store.pages().first?.prep)
        #expect(prep.steps.filter { $0.why != nil }.map(\.tool) == [.evenLight(0.5)])
        #expect(prep.outcome == .done("Legible"))
        #expect(prep.rounds == 2)
        #expect(await reader.readImages == [(try #require(prep.file) as NSString).lastPathComponent])
        #expect(FileManager.default.fileExists(atPath: try ImageLibrary(location: library.location).url(for: try #require(prep.file)).path))
        #expect(model.page(page.id)?.status == .toReview)
    }

    @Test func aRetakeHoldsThePageAcrossLaunchesUntilReadAnyway() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader([#"{"tool":"retake","why":"Finger over the page"}"#])
        let (model, page) = try await imported(library, reader)
        #expect(model.queue.first?.status == .held)
        #expect(model.page(page.id)?.prep?.retakeReason == "Finger over the page")
        #expect(await reader.readImages.isEmpty)

        let reopened = try await library.open(reader: reader)
        #expect(reopened.queue.first?.status == .held)
        #expect(await reader.readImages.isEmpty)
        reopened.retry(page.id)
        await reopened.readingTask?.value
        #expect(await reader.readImages.count == 1)
        #expect(reopened.page(page.id)?.status == .toReview)

        // Read Again reads it: the retake was already overruled.
        await reopened.readAgain(page.id)?.value
        await reopened.readingTask?.value
        #expect(await reader.readImages.count == 2)
        #expect(reopened.queue.first?.status == .ready)
    }

    @Test func useAsShotOnAPageAlreadyReadDropsItsReadingAndItsPreparedFile() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader([#"{"tool":"ink_contrast","amount":0.3,"why":"Faint"}"#, #"{"tool":"done","why":"Legible"}"#])
        let (model, page) = try await imported(library, reader)
        await read(page, model)
        let prepared = try ImageLibrary(location: library.location).url(for: try #require(model.page(page.id)?.prep?.file))

        await model.useAsShot(page.id)?.value
        await model.readingTask?.value
        #expect(model.page(page.id)?.prep == nil)
        #expect(try await library.store.pages().first?.prep == nil)
        #expect(!FileManager.default.fileExists(atPath: prepared.path))
        #expect(await reader.readImages.last == (page.imageFile as NSString).lastPathComponent)
        #expect(model.page(page.id)?.status == .toReview)
    }

    @Test func undoLastRoundOnAnUnreadPageKeepsTheVerdictAndChangesAtOnce() async throws {
        let library = try TestLibrary()
        defer { try? library.remove() }
        let reader = ScriptedReader([#"{"tool":"even_light","strength":0.5,"why":"Shadow"}"#, #"{"tool":"retake","why":"Blurred"}"#])
        let (model, page) = try await imported(library, reader)
        let before = try #require(model.page(page.id)?.prep)
        await model.undoLastRound(page.id)?.value
        let after = try #require(model.page(page.id)?.prep)
        #expect(!after.hasAIStep)
        #expect(after.outcome == .retake("Blurred"))
        #expect(after.file != before.file)
        #expect(model.queue.first?.status == .held)
        #expect(try await library.store.pages().first?.prep == after)
        #expect(!FileManager.default.fileExists(atPath: try ImageLibrary(location: library.location).url(for: try #require(before.file)).path))
    }

    @Test func theSummaryNamesWhatTheStepsLeftOn() {
        let quad = Quad(topLeft: .init(x: 0.1, y: 0.1), topRight: .init(x: 0.9, y: 0.1),
                        bottomRight: .init(x: 0.9, y: 0.9), bottomLeft: .init(x: 0.1, y: 0.9))
        let prep = PagePrep(file: "Images/p.jpg", steps: [PrepStep(.inkContrast(0.3), why: "Faint"), PrepStep(.corners(quad)),
                                                           PrepStep(.evenLight(0.5), why: "Shadow"), PrepStep(.evenLight(0), why: "Too flat")])
        #expect(prep.summary == "Cropped to the page, ink darkened.")
        #expect(prep.roundsText == "Prepared in 3 rounds")
        #expect(PagePrep(file: "Images/p.jpg", steps: [PrepStep(.corners(quad))]).roundsText == "Prepared")
        #expect(PagePrep(file: "Images/p.jpg", steps: []).summary == nil)
    }
}
