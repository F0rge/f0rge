import Foundation

/// `PageStore` in memory, for tests and SwiftUI previews.
public actor InMemoryPageStore: PageStore {
    private var pageList: [PageRecord] = []
    private var outputs: [ReaderOutput] = []
    private var correctionList: [CorrectionRecord] = []
    private var edits: [LineEdit] = []
    private var boxes: [PageID: [WordBox]] = [:]
    private var commentList: [Comment] = []
    private var entries: [GlossaryEntry] = []
    private var currentProfile: JournalProfile
    private var documents: [JournalDocument] = []

    public init(profile: JournalProfile = .default) {
        currentProfile = profile
    }

    public func pages() -> [PageRecord] { pageList.sorted { $0.order < $1.order } }
    public func save(_ page: PageRecord) { upsert(&pageList, page) }

    public func readerOutputs(for page: PageID) -> [ReaderOutput] { outputs.filter { $0.pageID == page } }
    public func save(_ output: ReaderOutput) {
        outputs.removeAll { $0.pageID == output.pageID && $0.role == output.role }
        outputs.append(output)
    }

    public func corrections() -> [CorrectionRecord] { correctionList }
    public func save(_ correction: CorrectionRecord) { upsert(&correctionList, correction) }
    public func deleteCorrection(id: UUID) { correctionList.removeAll { $0.id == id } }

    public func lineEdits(for page: PageID) -> [LineEdit] { edits.filter { $0.pageID == page } }
    public func save(_ edit: LineEdit) { upsert(&edits, edit) }

    public func saveWordBoxes(_ boxes: [WordBox], for page: PageID) { self.boxes[page] = boxes }
    public func wordBoxes(for page: PageID) -> [WordBox] { boxes[page] ?? [] }

    public func comments() -> [Comment] { commentList }
    public func save(_ comment: Comment) { upsert(&commentList, comment) }
    public func deleteComment(id: UUID) { commentList.removeAll { $0.id == id } }

    public func glossary() -> [GlossaryEntry] { entries }
    public func save(_ entry: GlossaryEntry) { upsert(&entries, entry) }
    public func deleteGlossaryEntry(id: UUID) { entries.removeAll { $0.id == id } }

    public func profile() -> JournalProfile { currentProfile }
    public func save(_ profile: JournalProfile) { currentProfile = profile }

    public func days() -> [JournalDocument] { documents }
    public func replaceDays(_ documents: [JournalDocument]) { self.documents = documents }

    private func upsert<T: Identifiable>(_ list: inout [T], _ item: T) {
        if let i = list.firstIndex(where: { $0.id == item.id }) { list[i] = item } else { list.append(item) }
    }
}
