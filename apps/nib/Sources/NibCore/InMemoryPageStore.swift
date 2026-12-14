import Foundation

/// `PageStore` in memory, for tests and SwiftUI previews. Rejects what `SQLiteStore`'s foreign keys reject,
/// with the same `SQLiteError.foreignKey`.
public actor InMemoryPageStore: PageStore {
    private var pageList: [PageRecord] = []
    private var outputs: [ReaderOutput] = []
    private var correctionList: [CorrectionRecord] = []
    private var edits: [LineEdit] = []
    private var boxes: [PageID: [WordBox]] = [:]
    private var lines: [PageID: [Int: NormalizedRect]] = [:]
    private var commentList: [Comment] = []
    private var entries: [GlossaryEntry] = []
    private var dismissed: [DismissedSuggestion] = []
    private var notebookList = [Notebook(id: Notebook.defaultID, name: "Notebook 1")]
    private var currentProfile: JournalProfile
    private var documents: [JournalDocument] = []

    public init(profile: JournalProfile = .default) {
        currentProfile = profile
    }

    public func pages() -> [PageRecord] { pageList.sorted { $0.order < $1.order } }
    public func save(_ page: PageRecord) throws {
        var page = page
        if let existing = pageList.first(where: { $0.id == page.id }) {
            page.order = existing.order
            page.notebookID = existing.notebookID
        }
        guard notebookList.contains(where: { $0.id == page.notebookID }) else { throw SQLiteError.foreignKey }
        upsert(&pageList, page)
    }
    public func reorderReviewedPages(notebookID: UUID, expected: [PageID], ordered: [PageID]) throws {
        guard notebookList.contains(where: { $0.id == notebookID }) else { throw PageOrderError.staleOrder }
        let changes = try ReviewedPageOrder.assignments(in: pages(), notebookID: notebookID, expected: expected, ordered: ordered)
        guard !changes.isEmpty else { return }
        let positions = Dictionary(uniqueKeysWithValues: changes.map { ($0.id, $0.order) })
        for index in pageList.indices {
            if let order = positions[pageList[index].id] { pageList[index].order = order }
        }
        documents = JournalDocument.days(from: pages(), profile: currentProfile)
    }
    public func movePage(id: PageID, from: UUID, to: UUID) throws -> PageRecord {
        let moved = try PageRecord.moved(id: id, from: from, to: to, notebooks: notebookList, pages: pageList)
        upsert(&pageList, moved)
        documents = JournalDocument.days(from: pages(), profile: currentProfile)
        return moved
    }
    public func removeFromLibrary(notebookID: UUID?, expectedPages: Set<PageID>) throws -> LibraryRemoval {
        let unused = try LibraryRemoval.unusedImages(notebookID: notebookID, expectedPages: expectedPages,
                                                     notebooks: notebookList, pages: pageList)
        for id in expectedPages { deletePage(id: id) }
        if let notebookID {
            notebookList.removeAll { $0.id == notebookID }
            if notebookList.isEmpty { notebookList.append(Notebook(name: "Notebook 1")) }
        }
        documents = JournalDocument.days(from: pages(), profile: currentProfile)
        return LibraryRemoval(notebooks: notebookList, unusedImages: unused)
    }
    public func deletePage(id: PageID) {
        pageList.removeAll { $0.id == id }
        deleteReaderOutputs(for: id)
        correctionList.removeAll { $0.pageID == id }
        edits.removeAll { $0.pageID == id }
        boxes[id] = nil
        lines[id] = nil
        commentList.removeAll { if case let .line(page, _) = $0.anchor { page == id } else { false } }
    }

    public func replaceReadings(_ readings: [PageReading]) throws {
        for reading in readings { try reading.validate(against: pageList.first { $0.id == reading.page.id }) }
        for reading in readings {
            let id = reading.page.id
            try save(reading.page)
            deleteReaderOutputs(for: id)
            correctionList.removeAll { $0.pageID == id }
            edits.removeAll { $0.pageID == id }
            for output in reading.outputs { try save(output) }
            for correction in reading.corrections { try save(correction) }
            for edit in reading.edits { try save(edit) }
            boxes[id] = reading.words
            lines[id] = reading.lines
        }
    }

    public func finishReading(_ id: PageID, keepingSecond: Bool) throws {
        guard let i = pageList.firstIndex(where: { $0.id == id }), outputs.contains(where: { $0.pageID == id && $0.role == .main })
        else { throw ReaderFailure("No saved reading.") }
        if !keepingSecond { outputs.removeAll { $0.pageID == id && $0.role == .second } }
        pageList[i].status = .toReview
    }

    public func readerOutputs(for page: PageID) -> [ReaderOutput] { outputs.filter { $0.pageID == page } }
    public func save(_ output: ReaderOutput) throws {
        try requirePage(output.pageID)
        outputs.removeAll { $0.pageID == output.pageID && $0.role == output.role }
        outputs.append(output)
    }
    public func deleteReaderOutputs(for page: PageID) { outputs.removeAll { $0.pageID == page } }

    public func corrections() -> [CorrectionRecord] { correctionList }
    public func save(_ correction: CorrectionRecord) throws {
        try requirePage(correction.pageID)
        upsert(&correctionList, correction)
    }
    public func deleteCorrection(id: UUID) { correctionList.removeAll { $0.id == id } }
    public func changeCorrections(deleting: [UUID], saving: [CorrectionRecord], edit: LineEdit?) throws {
        // Checked first, so a refused row changes nothing (SQLite rolls back).
        for page in saving.map(\.pageID) + [edit?.pageID].compactMap({ $0 }) { try requirePage(page) }
        for id in deleting { deleteCorrection(id: id) }
        for c in saving { try save(c) }
        if let edit { try save(edit) }
    }

    public func lineEdits(for page: PageID) -> [LineEdit] { edits.filter { $0.pageID == page } }
    public func save(_ edit: LineEdit) throws {
        try requirePage(edit.pageID)
        upsert(&edits, edit)
    }

    public func saveWordBoxes(_ boxes: [WordBox], for page: PageID) throws {
        if !boxes.isEmpty { try requirePage(page) } // no rows to insert, nothing for SQLite to reject
        self.boxes[page] = boxes
    }
    public func wordBoxes(for page: PageID) -> [WordBox] { boxes[page] ?? [] }
    public func saveLineBoxes(_ boxes: [Int: NormalizedRect], for page: PageID) throws {
        if !boxes.isEmpty { try requirePage(page) }
        lines[page] = boxes
    }
    public func lineBoxes(for page: PageID) -> [Int: NormalizedRect] { lines[page] ?? [:] }

    public func comments() -> [Comment] { commentList }
    public func save(_ comment: Comment) throws {
        switch comment.anchor {
        case let .line(page, _): try requirePage(page)
        case let .day(_, notebookID):
            guard notebookList.contains(where: { $0.id == notebookID }) else { throw SQLiteError.foreignKey }
        }
        upsert(&commentList, comment)
    }
    public func deleteComment(id: UUID) { commentList.removeAll { $0.id == id } }

    public func glossary() -> [GlossaryEntry] { entries }
    public func save(_ entry: GlossaryEntry) { upsert(&entries, entry) }
    public func deleteGlossaryEntry(id: UUID) { entries.removeAll { $0.id == id } }

    public func dismissedSuggestions() -> [DismissedSuggestion] { dismissed }
    public func dismiss(_ suggestion: DismissedSuggestion) { if !dismissed.contains(suggestion) { dismissed.append(suggestion) } }

    public func notebooks() -> [Notebook] { notebookList }
    public func createNotebook(name: String) -> Notebook {
        let notebook = Notebook(name: name)
        notebookList.append(notebook)
        return notebook
    }
    public func renameNotebook(id: UUID, to name: String) {
        if let i = notebookList.firstIndex(where: { $0.id == id }) { notebookList[i].name = name }
    }

    public func profile() -> JournalProfile { currentProfile }
    public func save(_ profile: JournalProfile) { currentProfile = profile }

    public func days() -> [JournalDocument] { documents }
    public func replaceDays(_ documents: [JournalDocument]) { self.documents = documents }

    private func requirePage(_ id: PageID) throws {
        guard pageList.contains(where: { $0.id == id }) else { throw SQLiteError.foreignKey }
    }

    private func upsert<T: Identifiable>(_ list: inout [T], _ item: T) {
        if let i = list.firstIndex(where: { $0.id == item.id }) { list[i] = item } else { list.append(item) }
    }
}
