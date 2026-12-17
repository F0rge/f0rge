import Foundation
import NibCore
import Testing

/// A fresh temporary folder, removed after `body`.
func withTempDir<T>(_ body: (URL) async throws -> T) async throws -> T {
    let dir = FileManager.default.temporaryDirectory.appending(path: "nib-tests-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    return try await body(dir)
}

enum StoreKind: String, CaseIterable, Sendable, CustomTestStringConvertible {
    case memory, sqlite
    var testDescription: String { rawValue }

    func make(in dir: URL) throws -> any PageStore {
        switch self {
        case .memory: InMemoryPageStore()
        case .sqlite: try SQLiteStore(url: LibraryLocation(folder: dir).database)
        }
    }
}

/// The same behaviour against both stores, so they cannot drift.
@Suite struct StoreContractTests {
    let at = Date(timeIntervalSinceReferenceDate: 812_345_678.123456)

    @Test(arguments: StoreKind.allCases) func pagesSortByOrderAndUpdateInPlace(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            var second = PageRecord(order: 2, imageFile: "Images/b.jpg", importedAt: at)
            let first = PageRecord(order: 1, imageFile: "Images/a.jpg", type: .monthlyReview, status: .reviewed, transcript: "· Mend the net", importedAt: at,
                                   sourceImage: "Images/spread.heic", quarterTurns: 3, splitFraction: 0.4875, side: 1)
            try await store.save(second)
            try await store.save(first)
            try await store.save(ReaderOutput(pageID: second.id, role: .main, readerName: "A", text: "x", createdAt: at))

            #expect(try await store.pages() == [first, second], "origin fields round-trip, and nil and 0 stay nil and 0")
            second.status = .toReview
            second.transcript = "- Tide was low"
            second.sourceImage = "Images/single.jpg"
            second.quarterTurns = 1
            try await store.save(second)

            #expect(try await store.pages() == [first, second])
            #expect(try await store.readerOutputs(for: second.id).count == 1, "re-saving a page keeps its outputs")
        }
    }

    @Test(arguments: StoreKind.allCases) func pagePrepRoundTripsAndIsReplacedOnSave(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let outline = Quad(topLeft: NormalizedPoint(x: 0.031, y: 0.02), topRight: NormalizedPoint(x: 0.97, y: 1.0 / 3.0),
                               bottomRight: NormalizedPoint(x: 0.95, y: 0.99), bottomLeft: NormalizedPoint(x: 0, y: 1))
            let steps = [PrepStep(.rotate(quarterTurns: 3)), PrepStep(.corners(outline)), PrepStep(.evenLight(0.6)),
                         PrepStep(.inkContrast(0.35), why: "Faint pencil in the margin"), PrepStep(.sharpen(0.2), why: "Soft at the bottom")]
            // Exhaustive on purpose: a new PrepTool case lands here, and needs a schema bump (Schema migration 7).
            #expect(Set(steps.map { step -> Int in
                switch step.tool {
                case .rotate: 0
                case .corners: 1
                case .evenLight: 2
                case .inkContrast: 3
                case .sharpen: 4
                }
            }).count == 5)
            var done = PageRecord(order: 1, imageFile: "Images/a.jpg", importedAt: at,
                                  prep: PagePrep(file: "Images/a-prep.jpg", steps: steps, outcome: .done("Every line reads")))
            var retake = PageRecord(order: 2, imageFile: "Images/b.jpg", importedAt: at,
                                    prep: PagePrep(file: "Images/b-prep.jpg", steps: [], outcome: .retake("A thumb covers two lines")))
            let automatic = PageRecord(order: 3, imageFile: "Images/c.jpg", importedAt: at,
                                       prep: PagePrep(file: "Images/c-prep.jpg", steps: [PrepStep(.evenLight(0))]))
            let asShot = PageRecord(order: 4, imageFile: "Images/d.jpg", importedAt: at)
            for page in [done, retake, automatic, asShot] { try await store.save(page) }

            let readback = kind == .sqlite ? try kind.make(in: dir) : store
            #expect(try await readback.pages() == [done, retake, automatic, asShot])
            done.prep?.steps.removeAll { $0.why != nil }
            done.prep?.outcome = nil
            retake.prep = nil
            try await readback.save(done)
            try await readback.replaceReadings([PageReading(page: retake)])
            let again = kind == .sqlite ? try kind.make(in: dir) : readback
            #expect(try await again.pages() == [done, retake, automatic, asShot], "a save or a new reading replaces the prep, nil included")
        }
    }

    @Test(arguments: StoreKind.allCases) func aNewPhotoIsAcceptedOnlyForARetake(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            var page = PageRecord(order: 1, imageFile: "Images/a.jpg", importedAt: at, sourceImage: "Images/old.jpg")
            try await store.save(page)
            try await store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "- Old"))
            page.imageFile = "Images/b.jpg"
            page.sourceImage = "Images/new.jpg"
            await #expect(throws: ReaderFailure.self) { try await store.replaceReadings([PageReading(page: page)]) }
            #expect(try await store.readerOutputs(for: page.id).count == 1)
            var retake = PageReading(page: page)
            retake.newPhoto = true
            try await store.replaceReadings([retake])
            #expect(try await store.pages() == [page])
            #expect(try await store.readerOutputs(for: page.id).isEmpty)
        }
    }

    @Test(arguments: StoreKind.allCases) func readerOutputReplacesSamePageAndRole(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            let other = PageRecord(order: 2, imageFile: "Images/b.jpg")
            try await store.save(page)
            try await store.save(other)
            try await store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "A", text: "old", createdAt: at))
            let newer = ReaderOutput(pageID: page.id, role: .main, readerName: "C", text: "new", createdAt: at)
            let second = ReaderOutput(pageID: page.id, role: .second, readerName: "B", text: "other", createdAt: at)
            try await store.save(newer)
            try await store.save(second)

            #expect(Set(try await store.readerOutputs(for: page.id)) == [newer, second])
            #expect(try await store.readerOutputs(for: other.id).isEmpty)
        }
    }

    @Test(arguments: StoreKind.allCases) func reviewedPageOrderPreservesAttachmentsAndOtherSlots(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let travel = try await store.createNotebook(name: "Travel")
            var first = PageRecord(order: 10, imageFile: "Images/a.jpg", status: .reviewed,
                                   transcript: "02/11/2026\n- Drew the harbour", importedAt: at)
            let waiting = PageRecord(order: 20, imageFile: "Images/b.jpg", status: .toReview, importedAt: at)
            let other = PageRecord(notebookID: travel.id, order: 30, imageFile: "Images/c.jpg", status: .reviewed,
                                   transcript: "- Wind from the bay", importedAt: at)
            var last = PageRecord(order: 40, imageFile: "Images/d.jpg", status: .reviewed,
                                  transcript: "- Walked home", importedAt: at, sourceImage: "Images/spread.jpg", side: 1,
                                  prep: PagePrep(file: "Images/d-prep.jpg", steps: [PrepStep(.sharpen(0.5))], outcome: .done("Clear")))
            for page in [first, waiting, other, last] { try await store.save(page) }
            let note = Comment(anchor: .line(page: last.id, line: 0), text: "Bring the map next time", createdAt: at)
            let output = ReaderOutput(pageID: last.id, role: .main, readerName: "A", text: "- Walked home", createdAt: at)
            let box = NormalizedRect(x: 0.1, y: 0.2, width: 0.5, height: 0.1)
            try await store.save(note)
            try await store.save(output)
            try await store.saveLineBoxes([0: box], for: last.id)

            let before = [first.id, last.id]
            let after = [last.id, first.id]
            try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: before, ordered: after)
            let oldFirstOrder = first.order
            first.order = last.order
            last.order = oldFirstOrder

            let readback = kind == .sqlite ? try kind.make(in: dir) : store
            #expect(try await readback.pages() == [last, waiting, other, first])
            #expect(try await readback.comments() == [note])
            #expect(try await readback.readerOutputs(for: last.id) == [output])
            #expect(try await readback.lineBoxes(for: last.id) == [0: box])
            let reviewed = [last, other, first].map {
                ReviewedPage(id: $0.id, type: $0.type, page: ParsedPage(parsing: $0.transcript ?? "", profile: .default), notebookID: $0.notebookID)
            }
            #expect(try await readback.days() == JournalDocument.assemble(reviewed))
            try await readback.reorderReviewedPages(notebookID: Notebook.defaultID, expected: after, ordered: after)
            #expect(try await readback.pages() == [last, waiting, other, first])
        }
    }

    /// Only the reorder API moves a page: a save from a copy read before the move (Done in Review, a relabel) keeps
    /// the page where the reorder put it.
    @Test(arguments: StoreKind.allCases) func savingAStaleCopyKeepsTheReorderedPosition(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let first = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .reviewed, transcript: "- Walked", importedAt: at)
            var second = PageRecord(order: 2, imageFile: "Images/b.jpg", status: .reviewed, transcript: "- Swam", importedAt: at)
            try await store.save(first)
            try await store.save(second)
            try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: [first.id, second.id], ordered: [second.id, first.id])
            second.transcript = "- Swam far"
            try await store.save(second) // still order 2
            let readback = kind == .sqlite ? try kind.make(in: dir) : store
            let pages = try await readback.pages()
            #expect(pages.map(\.id) == [second.id, first.id])
            #expect(pages.first?.order == 1)
            #expect(pages.first?.transcript == "- Swam far")
        }
    }

    @Test(arguments: StoreKind.allCases) func invalidOrStalePageOrderDoesNotChangeTheLibrary(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let travel = try await store.createNotebook(name: "Travel")
            let first = PageRecord(order: 10, imageFile: "Images/a.jpg", status: .reviewed)
            let waiting = PageRecord(order: 20, imageFile: "Images/b.jpg", status: .toReview)
            let last = PageRecord(order: 30, imageFile: "Images/c.jpg", status: .reviewed)
            let other = PageRecord(notebookID: travel.id, order: 40, imageFile: "Images/d.jpg", status: .reviewed)
            let original = [first, waiting, last, other]
            for page in original { try await store.save(page) }

            let expected = [first.id, last.id]
            for invalid in [[first.id, first.id], [last.id], [first.id, waiting.id], [first.id, other.id]] {
                await #expect(throws: PageOrderError.invalidPermutation) {
                    try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: expected, ordered: invalid)
                }
            }
            for stale in [[last.id, first.id], [first.id], [first.id, waiting.id], [first.id, other.id]] {
                await #expect(throws: PageOrderError.staleOrder) {
                    try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: stale, ordered: stale.reversed())
                }
            }
            await #expect(throws: PageOrderError.staleOrder) {
                try await store.reorderReviewedPages(notebookID: UUID(), expected: [], ordered: [])
            }
            #expect(try await store.pages() == original)
        }
    }

    @Test(arguments: StoreKind.allCases) func duplicateLegacySlotsRejectMoves(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let first = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .reviewed)
            let second = PageRecord(order: 1, imageFile: "Images/b.jpg", status: .reviewed)
            try await store.save(first)
            try await store.save(second)
            let original = try await store.pages()
            let ids = original.map(\.id)
            try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: ids, ordered: ids)
            await #expect(throws: PageOrderError.duplicateSlots) {
                try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: ids, ordered: ids.reversed())
            }
            #expect(try await store.pages() == original)
        }
    }

    @Test(arguments: StoreKind.allCases) func deletingReaderOutputsClearsOnlyThatPage(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg"), other = PageRecord(order: 2, imageFile: "Images/b.jpg")
            try await store.save(page)
            try await store.save(other)
            for p in [page, other] {
                for role in [ReaderRole.main, .second] { try await store.save(ReaderOutput(pageID: p.id, role: role, readerName: "A", text: "t", createdAt: at)) }
            }
            try await store.deleteReaderOutputs(for: page.id)
            try await store.deleteReaderOutputs(for: UUID()) // missing page: nothing to do

            #expect(try await store.readerOutputs(for: page.id).isEmpty)
            #expect(try await store.readerOutputs(for: other.id).count == 2)
            #expect(try await store.pages().count == 2, "the page itself stays")
            try await store.save(ReaderOutput(pageID: page.id, role: .main, readerName: "B", text: "again", createdAt: at))
            #expect(try await store.readerOutputs(for: page.id).map(\.text) == ["again"])
        }
    }

    @Test(arguments: StoreKind.allCases) func deletingAPageCascades(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg"), kept = PageRecord(order: 2, imageFile: "Images/b.jpg")
            try await store.save(page)
            try await store.save(kept)
            for p in [page, kept] {
                try await store.save(ReaderOutput(pageID: p.id, role: .main, readerName: "A", text: "t"))
                try await store.save(CorrectionRecord(pageID: p.id, line: 0, tokens: 0..<1, mainReading: "a", final: "b", resolution: .typed))
                try await store.save(LineEdit(pageID: p.id, line: 0, before: "a", after: "b"))
                try await store.saveWordBoxes([WordBox(text: "a", rect: NormalizedRect(x: 0, y: 0, width: 0.1, height: 0.1), line: 0)], for: p.id)
                try await store.saveLineBoxes([0: NormalizedRect(x: 0, y: 0, width: 1, height: 0.1)], for: p.id)
                try await store.save(Comment(anchor: .line(page: p.id, line: 0), text: "c"))
            }
            let dayComment = Comment(anchor: .day(JournalDate(year: 2026, month: 2, day: 2), notebookID: Notebook.defaultID), text: "day")
            try await store.save(dayComment)

            try await store.deletePage(id: page.id)
            try await store.deletePage(id: UUID()) // missing page: nothing to do

            #expect(try await store.pages().map(\.id) == [kept.id])
            #expect(try await store.readerOutputs(for: page.id).isEmpty)
            #expect(try await store.lineEdits(for: page.id).isEmpty)
            #expect(try await store.wordBoxes(for: page.id).isEmpty)
            #expect(try await store.lineBoxes(for: page.id).isEmpty)
            #expect(try await store.corrections().map(\.pageID) == [kept.id])
            #expect(try await store.comments().count == 2, "the kept page's line comment and the day comment")
            #expect(try await store.comments().contains(dayComment))
            #expect(try await store.readerOutputs(for: kept.id).count == 1)
            #expect(try await store.lineEdits(for: kept.id).count == 1)
            #expect(try await store.wordBoxes(for: kept.id).count == 1)
            #expect(try await store.lineBoxes(for: kept.id).count == 1)
            await #expect(throws: SQLiteError.foreignKey) { try await store.save(LineEdit(pageID: page.id, line: 0, before: "a", after: "b")) }
        }
    }

    @Test(arguments: StoreKind.allCases) func correctionsRoundTripAndUndo(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            try await store.save(page)
            var boxed = CorrectionRecord(pageID: page.id, line: 3, tokens: 2..<4, mainReading: "Brindle Warks", secondReading: "Brindle Works",
                                         final: "Brindle Works", resolution: .choseSecond,
                                         wordBox: NormalizedRect(x: 0.1, y: 0.25, width: 0.3, height: 0.05), timestamp: at)
            let plain = CorrectionRecord(pageID: page.id, line: 0, tokens: 0..<1, mainReading: "77", final: "11", resolution: .glossaryFix, timestamp: at)
            try await store.save(boxed)
            try await store.save(plain)
            boxed.final = "Brindle Wharf"
            boxed.resolution = .typed
            try await store.save(boxed)
            #expect(try await store.corrections() == [boxed, plain])

            try await store.deleteCorrection(id: boxed.id)
            #expect(try await store.corrections() == [plain])
            try await store.save(boxed) // redo
            #expect(Set(try await store.corrections()) == [boxed, plain])
        }
    }

    @Test(arguments: StoreKind.allCases) func correctionChangesAreAllOrNothing(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg", importedAt: at)
            try await store.save(page)
            func fix(_ final: String, page id: PageID = page.id) -> CorrectionRecord {
                CorrectionRecord(pageID: id, line: 0, tokens: 0..<1, mainReading: "Mira", final: final, resolution: .typedUnflagged, timestamp: at)
            }
            let old = fix("Mara")
            try await store.save(old)
            let new = [fix("Maria"), fix("Mora")], edit = LineEdit(pageID: page.id, line: 0, before: "Mira", after: "Maria", timestamp: at)
            try await store.changeCorrections(deleting: [old.id], saving: new, edit: edit)
            #expect(try await store.corrections() == new)
            #expect(try await store.lineEdits(for: page.id) == [edit])

            // A row the store refuses (its page is gone) leaves everything as it was: nothing deleted, nothing saved.
            await #expect(throws: (any Error).self) {
                try await store.changeCorrections(deleting: new.map(\.id), saving: [fix("Mura"), fix("x", page: PageID())], edit: nil)
            }
            #expect(try await store.corrections() == new)
        }
    }

    @Test(arguments: StoreKind.allCases) func lineEditsArePerPage(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let a = PageRecord(order: 1, imageFile: "Images/a.jpg"), b = PageRecord(order: 2, imageFile: "Images/b.jpg")
            try await store.save(a)
            try await store.save(b)
            var edit = LineEdit(pageID: a.id, line: 4, before: "· Call Ana", after: "· Call Ana re boat", timestamp: at)
            try await store.save(edit)
            let later = LineEdit(pageID: a.id, line: 1, before: "- Tide low", after: "- Tide was low", timestamp: at)
            try await store.save(later)
            edit.after = "x Call Ana re boat"
            try await store.save(edit)
            #expect(try await store.lineEdits(for: a.id) == [edit, later], "replay order is first-saved order")
            #expect(try await store.lineEdits(for: b.id).isEmpty)
        }
    }

    @Test(arguments: StoreKind.allCases) func notebooksStartWithDefaultAndHoldPages(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            #expect(try await store.notebooks() == [Notebook(id: Notebook.defaultID, name: "Notebook 1")])

            let second = try await store.createNotebook(name: "Notebook 2")
            let third = try await store.createNotebook(name: "Travel")
            try await store.renameNotebook(id: second.id, to: "Winter")
            try await store.renameNotebook(id: UUID(), to: "Nowhere")
            #expect(try await store.notebooks().map(\.name) == ["Notebook 1", "Winter", "Travel"])
            #expect(try await store.notebooks().map(\.id) == [Notebook.defaultID, second.id, third.id])

            let first = PageRecord(order: 1, imageFile: "Images/a.jpg")
            let original = PageRecord(notebookID: third.id, order: 2, imageFile: "Images/b.jpg", importedAt: at)
            try await store.save(first)
            try await store.save(original)
            let moved = try await store.movePage(id: original.id, from: third.id, to: second.id)
            #expect(try await store.pages().map(\.notebookID) == [Notebook.defaultID, second.id])
            _ = try await store.removeFromLibrary(notebookID: third.id, expectedPages: [])
            try await store.save(original) // A session opened before the move still points at the deleted notebook.
            #expect(try await store.pages() == [first, moved])
        }
    }

    @Test(arguments: StoreKind.allCases) func rejectsRowsPointingAtMissingPagesAndNotebooks(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let missing = UUID()
            let box = WordBox(text: "a", rect: NormalizedRect(x: 0, y: 0, width: 0.1, height: 0.1), line: 0)
            await #expect(throws: SQLiteError.foreignKey) { try await store.save(PageRecord(notebookID: UUID(), order: 1, imageFile: "Images/a.jpg")) }
            await #expect(throws: SQLiteError.foreignKey) { try await store.save(ReaderOutput(pageID: missing, role: .main, readerName: "A", text: "t")) }
            await #expect(throws: SQLiteError.foreignKey) {
                try await store.save(CorrectionRecord(pageID: missing, line: 0, tokens: 0..<1, mainReading: "a", final: "b", resolution: .typed))
            }
            await #expect(throws: SQLiteError.foreignKey) { try await store.save(LineEdit(pageID: missing, line: 0, before: "a", after: "b")) }
            await #expect(throws: SQLiteError.foreignKey) { try await store.saveWordBoxes([box], for: missing) }
            await #expect(throws: SQLiteError.foreignKey) { try await store.saveLineBoxes([0: box.rect], for: missing) }
            await #expect(throws: SQLiteError.foreignKey) { try await store.save(Comment(anchor: .line(page: missing, line: 0), text: "c")) }

            try await store.saveWordBoxes([], for: missing) // nothing to insert, nothing to reject
            try await store.saveLineBoxes([:], for: missing)
            let date = JournalDate(year: 2026, month: 2, day: 2)
            await #expect(throws: SQLiteError.foreignKey) {
                try await store.save(Comment(anchor: .day(date, notebookID: missing), text: "missing notebook"))
            }
            try await store.save(Comment(anchor: .day(date, notebookID: Notebook.defaultID), text: "day comments need no page"))
            #expect(try await store.pages().isEmpty)
            #expect(try await store.readerOutputs(for: missing).isEmpty)
            #expect(try await store.corrections().isEmpty)
            #expect(try await store.lineEdits(for: missing).isEmpty)
            #expect(try await store.wordBoxes(for: missing).isEmpty)
            #expect(try await store.comments().count == 1)
        }
    }

    @Test(arguments: StoreKind.allCases) func dismissedSuggestionsPersistOnce(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            #expect(try await store.dismissedSuggestions().isEmpty)
            let suggestion = GlossarySuggestion(term: "Brindle Works", misreads: ["Bundle Works", "Brindle Warks"], count: 2)
            let dismissed = DismissedSuggestion(suggestion)
            try await store.dismiss(dismissed)
            try await store.dismiss(DismissedSuggestion(GlossarySuggestion(term: "brindle works", misreads: ["Brindle Warks", "Bundle, Works"], count: 3)))
            let quirk = DismissedSuggestion(GlossarySuggestion(term: "11", misreads: ["77"], count: 2))
            try await store.dismiss(quirk)

            #expect(try await store.dismissedSuggestions() == [dismissed, quirk], "same term and misreads in another form dismiss once")
            let grown = GlossarySuggestion(term: "Brindle Works", misreads: ["Bundle Works", "Brindle Warks", "Brindel Works"], count: 4)
            #expect(!Set(try await store.dismissedSuggestions()).contains(DismissedSuggestion(grown)), "a new misread brings it back")
        }
    }

    @Test(arguments: StoreKind.allCases) func wordBoxesReplaceInReadingOrder(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            try await store.save(page)
            let boxes = [
                WordBox(text: "Mend", rect: NormalizedRect(x: 0.1, y: 0.2, width: 0.08, height: 0.03), line: 0),
                WordBox(text: "the", rect: NormalizedRect(x: 0.2, y: 0.2, width: 0.04, height: 0.03), line: 0),
                WordBox(text: "net", rect: NormalizedRect(x: 0.1, y: 0.3, width: 0.05, height: 0.03), line: 1),
            ]
            try await store.saveWordBoxes(boxes, for: page.id)
            #expect(try await store.wordBoxes(for: page.id) == boxes)
            try await store.saveWordBoxes([boxes[2]], for: page.id)
            #expect(try await store.wordBoxes(for: page.id) == [boxes[2]])
            #expect(try await store.wordBoxes(for: UUID()).isEmpty)
        }
    }

    @Test(arguments: StoreKind.allCases) func lineBoxesReplaceByLine(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            try await store.save(page)
            #expect(try await store.lineBoxes(for: page.id).isEmpty, "never boxed")
            let lines = [0: NormalizedRect(x: 0.05, y: 0.2, width: 0.9, height: 0.04), 2: NormalizedRect(x: 0.05, y: 0.3, width: 0.7, height: 0.04)]
            let words = [WordBox(text: "Mend", rect: NormalizedRect(x: 0.1, y: 0.2, width: 0.08, height: 0.03), line: 0)]
            try await store.saveWordBoxes(words, for: page.id)
            try await store.saveLineBoxes(lines, for: page.id)
            #expect(try await store.lineBoxes(for: page.id) == lines)
            #expect(try await store.wordBoxes(for: page.id) == words, "line and word boxes are stored apart")
            try await store.saveLineBoxes([1: lines[2]!], for: page.id)
            #expect(try await store.lineBoxes(for: page.id) == [1: lines[2]!])
            #expect(try await store.wordBoxes(for: page.id) == words)
        }
    }

    @Test(arguments: StoreKind.allCases) func commentsOnLinesAndDays(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            try await store.save(page)
            var onLine = Comment(anchor: .line(page: page.id, line: 2), text: "ask about the ferry", createdAt: at)
            let onDay = Comment(anchor: .day(JournalDate(year: 2026, month: 17, day: 3), notebookID: Notebook.defaultID), text: "rainy", createdAt: at)
            try await store.save(onLine)
            try await store.save(onDay)
            onLine.text = "ask about the late ferry"
            try await store.save(onLine)
            #expect(try await store.comments() == [onLine, onDay])
            try await store.deleteComment(id: onLine.id)
            #expect(try await store.comments() == [onDay])
        }
    }

    @Test(arguments: StoreKind.allCases) func glossaryRoundTrips(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            var term = GlossaryEntry(term: "Brindle Works", kind: .project, misreads: ["Brindle Warks", "Bundle Works"], note: "the workshop")
            let quirk = GlossaryEntry(term: "11", kind: .quirk, misreads: ["77"], mode: .fixSilently)
            try await store.save(term)
            try await store.save(quirk)
            term.misreads.append("Brindel Works")
            try await store.save(term)
            #expect(try await store.glossary() == [term, quirk])
            try await store.deleteGlossaryEntry(id: term.id)
            #expect(try await store.glossary() == [quirk])
        }
    }

    @Test(arguments: StoreKind.allCases) func profileDefaultsThenRoundTrips(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            #expect(try await store.profile() == .default)
            var profile = JournalProfile.default
            profile.signifiers.append(Signifier(symbol: "↳", name: "Sub-item", meaning: .subItem, exampleCropIDs: ["crop-1"]))
            profile.signifiers.append(Signifier(symbol: "!", name: "Priority", meaning: .modifier))
            profile.dateFormat = .yearMonthDay
            profile.pageTypes = [.daily, .undated]
            try await store.save(profile)
            #expect(try await store.profile() == profile)
        }
    }

    @Test(arguments: StoreKind.allCases) func daysAreReplacedWholesale(kind: StoreKind) async throws {
        try await withTempDir { dir in
            let store = try kind.make(in: dir)
            let page = ReviewedPage(id: UUID(), type: .daily, page: ParsedPage(
                parsing: "02/02/2026\n· Mend the net\n03/02/2026\n- Tide was low\nand cold", profile: .default))
            let docs = JournalDocument.assemble([page])
            #expect(docs.count == 2)
            try await store.replaceDays(docs)
            #expect(try await store.days() == docs)
            try await store.replaceDays([docs[1]])
            #expect(try await store.days() == [docs[1]])
        }
    }
}
