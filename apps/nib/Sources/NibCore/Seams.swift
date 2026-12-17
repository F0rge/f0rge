import Foundation

// Interfaces for phase 2. Adapters live in Readers/ (Ollama, OpenRouter, Codex, Claude, word boxes)
// and the SQLite store in Store/.

public enum ReaderError: Error, Sendable, Equatable {
    /// Signed out, stopped or unreachable: the reader goes offline and its pages retry when it is back.
    case unavailable(String)
}

/// A model that transcribes a page image into the reader output format.
public protocol Reader: Sendable {
    /// Shown in Settings and stored with each output, e.g. "Claude" or "gemma4:31b".
    var name: String { get }
    /// - Parameters:
    ///   - image: the page crop.
    ///   - prompt: from `ReaderPrompt.build`.
    ///   - attachments: example page images, then signifier crops, in prompt order.
    /// - Throws: `ReaderError.unavailable` when the reader cannot be reached; anything else is a failed read.
    func read(image: URL, prompt: String, attachments: [URL]) async throws -> String
    /// `read`, reporting progress while it runs. Readers that cannot report any never call `progress`.
    /// - Parameter progress: called on a background thread, in order; hop to the main actor with `Task { @MainActor in … }`.
    ///   Reasoning text quotes the page: show it, never log it.
    func read(image: URL, prompt: String, attachments: [URL],
              progress: @escaping @Sendable (ReadProgress) -> Void) async throws -> String
}

extension Reader {
    public func read(image: URL, prompt: String, attachments: [URL],
                     progress: @escaping @Sendable (ReadProgress) -> Void) async throws -> String {
        try await read(image: image, prompt: prompt, attachments: attachments)
    }
}

/// What a reader is doing while it reads a page.
public enum ReadProgress: Sendable, Equatable {
    /// A chunk of summarized reasoning; append chunks in order.
    case thinking(String)
    /// The transcript started; sent once.
    case writing
    /// The model finished (a read can still throw after this, e.g. signed out).
    case finished(ReadStats)
}

/// Numbers from one read. Each is nil when the reader did not report it.
public struct ReadStats: Sendable, Equatable {
    /// The model that answered, as the reader resolved it (e.g. a full id for an alias).
    public var model: String?
    /// The effort asked for; nil when left to the reader's default.
    public var effort: String?
    /// Wall time of the whole read, and time to the first token.
    public var durationMs: Int?
    public var ttftMs: Int?
    /// Every prompt token, cached or not.
    public var inputTokens: Int?
    /// Reasoning and transcript.
    public var outputTokens: Int?

    public init(model: String? = nil, effort: String? = nil, durationMs: Int? = nil, ttftMs: Int? = nil,
                inputTokens: Int? = nil, outputTokens: Int? = nil) {
        self.model = model
        self.effort = effort
        self.durationMs = durationMs
        self.ttftMs = ttftMs
        self.inputTokens = inputTokens
        self.outputTokens = outputTokens
    }
}

/// A doubt's stored box: its words, their rect on the page and their transcript line.
public struct WordBox: Sendable, Hashable, Codable {
    public var text: String
    public var rect: NormalizedRect
    public var line: Int

    public init(text: String, rect: NormalizedRect, line: Int) {
        self.text = text
        self.rect = rect
        self.line = line
    }
}

extension WordBox {
    /// Stored boxes for doubts keyed by line and text, in reading order: the k-th doubt with a line and text takes the
    /// k-th stored box with them. When the counts differ (a word repeated on a line and only some copies boxed), none
    /// of those doubts gets a box: there is no telling which copy a box belongs to.
    public static func matched(_ keys: [(line: Int, text: String)], in boxes: [WordBox]) -> [NormalizedRect?] {
        func key(_ line: Int, _ text: String) -> String { "\(line)\u{0}\(text)" }
        let stored = Dictionary(grouping: boxes) { key($0.line, $0.text) }
        let wanted = Dictionary(grouping: keys) { key($0.line, $0.text) }.mapValues(\.count)
        var seen: [String: Int] = [:]
        return keys.map { k in
            let id = key(k.line, k.text), n = seen[id, default: 0]
            seen[id] = n + 1
            guard let s = stored[id], s.count == wanted[id] else { return nil }
            return s[n].rect
        }
    }
}

/// Places doubts on the page photo (`WordLocator`; the demo has a fake). Rects are normalized with a top-left origin.
public protocol BoxLocator: Sendable {
    /// A box for each word or mark doubt, grounded on the thing itself; nil where none would be right.
    /// For a signifier example crop, ask for one mark flag: `DoubtFlag(line: l, tokens: 0..<0, reason: .unknownSignifier)`.
    /// - Parameter lines: line anchors kept from an earlier call (`LocatedBoxes.lines`), so the lines are not boxed
    ///   again; empty boxes them now when a flag needs them.
    /// - Throws: `LocatorError` or `CancellationError`.
    /// - Parameter progress: called with how many flags are done after each one is asked for.
    func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL, lines: [Int: NormalizedRect],
               progress: @escaping @Sendable (Int) -> Void) async throws -> LocatedBoxes
}

extension BoxLocator {
    public func boxes(for flags: [DoubtFlag], page: ParsedPage, image: URL, lines: [Int: NormalizedRect]) async throws -> LocatedBoxes {
        try await boxes(for: flags, page: page, image: image, lines: lines) { _ in }
    }
}

public struct LocatedBoxes: Sendable, Hashable {
    /// Each transcript line's box: only where to crop around a doubt, never shown. About a third sit half a line or more
    /// off their line on a real page; the padded crop still holds the target. Empty when the lines could not be boxed.
    public var lines: [Int: NormalizedRect]
    /// One per flag, in order: the word(s) or the line-start mark, grounded in a crop around its line. nil when the model
    /// did not find it, the line has no anchor, or the flag has nothing on the page (an insertion).
    public var doubts: [NormalizedRect?]

    public init(lines: [Int: NormalizedRect] = [:], doubts: [NormalizedRect?] = []) {
        self.lines = lines
        self.doubts = doubts
    }
}

/// What a word clicked in review (any word, not only a doubt) needs before its own grounding call. A page counts as
/// located once it has line anchors, so anchors are stored only where they are all there is to locate: a page whose
/// doubts still need boxes gets them, with its anchors, from the pipeline.
public enum WordBoxPlan: Equatable, Sendable {
    /// Anchors stored: one word call in the line's crop.
    case ground
    /// No doubts to box (a reviewed page, or nothing flagged): box the lines here, store them, then the word.
    case anchorFirst
    /// Its doubts are not located yet: the pipeline locates the page (put it first), the word waits.
    case waitForPipeline
    /// Its lines could not be boxed this launch (asked again at the next), or a line call is already running.
    case none

    public static func plan(hasAnchors: Bool, doubtsPending: Bool, linesFailed: Bool, lineCallInFlight: Bool) -> WordBoxPlan {
        if hasAnchors { return .ground }
        if linesFailed || lineCallInFlight { return .none }
        return doubtsPending ? .waitForPipeline : .anchorFirst
    }
}

/// Why a page got no boxes. Anything else (an invalid or cut-off reply) gives nil boxes, not an error.
public enum LocatorError: Error, Sendable, Equatable {
    /// Ollama is not running or is busy: retry later.
    case unavailable(String)
    /// The model is not installed, or is an Ollama cloud model (never sent pages): retry only after the setting changes
    /// or at the next launch.
    case notInstalled(String)
    /// This page failed (its image, or an Ollama error such as HTTP 500): move on to the next page.
    case failed(String)
}

public enum PageStatus: String, Sendable, Hashable, Codable {
    case queued, toReview, reviewed
}

/// A physical notebook; pages belong to one. Listed in the order they were created.
public struct Notebook: Sendable, Hashable, Codable, Identifiable {
    /// "Notebook 1": every store starts with it, and pages default to it.
    public static let defaultID = UUID(uuidString: "00000000-0000-0000-0000-000000000001")!

    public var id: UUID
    public var name: String

    public init(id: UUID = UUID(), name: String) {
        self.id = id
        self.name = name
    }
}

/// A glossary suggestion you dismissed; it stays hidden until its misreads change.
/// Check a suggestion with `dismissed.contains(DismissedSuggestion(suggestion))`.
public struct DismissedSuggestion: Sendable, Hashable, Codable {
    /// The term, normalized like glossary keys.
    public var term: String
    /// The misreads, normalized, sorted and joined by newlines.
    public var misreadsKey: String

    public init(term: String, misreadsKey: String) {
        self.term = term
        self.misreadsKey = misreadsKey
    }

    public init(_ suggestion: GlossarySuggestion) {
        func key(_ s: String) -> String {
            s.split(separator: " ").map { Words.normalized(String($0)) }.filter { !$0.isEmpty }.joined(separator: " ")
        }
        self.init(term: key(suggestion.term), misreadsKey: suggestion.misreads.map(key).sorted().joined(separator: "\n"))
    }
}

/// An imported page. `transcript` is the reviewed text in reader format (`ParsedPage.text`).
public struct PageRecord: Sendable, Hashable, Codable, Identifiable {
    public var id: PageID
    public var notebookID: UUID
    /// Position in the journal, for day assembly.
    public var order: Int
    /// Page crop, relative to the library folder.
    public var imageFile: String
    public var type: PageType
    public var status: PageStatus
    public var transcript: String?
    public var importedAt: Date
    /// The original photo the crop was made from, relative to the library folder; nil for pages imported before it was kept.
    public var sourceImage: String?
    /// Clockwise quarter turns applied to the source photo.
    public var quarterTurns: Int
    /// Where a two-page spread was split, as a fraction of the rotated photo's width; nil means no split.
    public var splitFraction: Double?
    /// Which half of a split spread this page is: 0 left, 1 right; nil when not split.
    public var side: Int?
    /// The prepared copy of the page crop that readers, word boxes and Review use; nil means the page crop as shot.
    public var prep: PagePrep?

    public init(id: PageID = UUID(), notebookID: UUID = Notebook.defaultID, order: Int, imageFile: String, type: PageType = .daily,
                status: PageStatus = .queued, transcript: String? = nil, importedAt: Date = Date(),
                sourceImage: String? = nil, quarterTurns: Int = 0, splitFraction: Double? = nil, side: Int? = nil, prep: PagePrep? = nil) {
        self.id = id
        self.notebookID = notebookID
        self.order = order
        self.imageFile = imageFile
        self.type = type
        self.status = status
        self.transcript = transcript
        self.importedAt = importedAt
        self.sourceImage = sourceImage
        self.quarterTurns = quarterTurns
        self.splitFraction = splitFraction
        self.side = side
        self.prep = prep
    }
}

public enum ReaderRole: String, Sendable, Hashable, Codable {
    case main, second
}

public struct ReaderOutput: Sendable, Hashable, Codable {
    public var pageID: PageID
    public var role: ReaderRole
    public var readerName: String
    public var text: String
    public var createdAt: Date

    public init(pageID: PageID, role: ReaderRole, readerName: String, text: String, createdAt: Date = Date()) {
        self.pageID = pageID
        self.role = role
        self.readerName = readerName
        self.text = text
        self.createdAt = createdAt
    }
}

/// A comment on a line or a day; never part of the transcript.
public struct Comment: Sendable, Hashable, Codable, Identifiable {
    public enum Anchor: Sendable, Hashable, Codable {
        case line(page: PageID, line: Int)
        case day(JournalDate, notebookID: UUID)
    }

    public var id: UUID
    public var anchor: Anchor
    public var text: String
    public var createdAt: Date

    public init(id: UUID = UUID(), anchor: Anchor, text: String, createdAt: Date = Date()) {
        self.id = id
        self.anchor = anchor
        self.text = text
        self.createdAt = createdAt
    }
}

public enum PageOrderError: LocalizedError, Sendable, Equatable {
    case invalidPermutation, staleOrder, duplicateSlots

    public var errorDescription: String? {
        switch self {
        case .invalidPermutation: "The new order must contain each reviewed page exactly once."
        case .staleOrder: "The notebook changed. Check its pages and try again."
        case .duplicateSlots: "Some reviewed pages share the same position, so they cannot be reordered."
        }
    }
}

/// Moving one reviewed page within its notebook's reading order: the reviewed pages trade their existing slots, so
/// pages waiting for review and other notebooks keep theirs. The app applies a move to its pages at once and queues
/// the store write behind the writes before it; each move (and its undo) is worked out from the order the moves
/// before it left, which is the order the store has by the time the write runs.
public struct PageMove: Sendable, Equatable {
    public let notebookID: UUID
    /// The notebook's reviewed pages in order before the move, and after.
    public let expected: [PageID]
    public let ordered: [PageID]

    public var inverse: PageMove { PageMove(notebookID: notebookID, expected: ordered, ordered: expected) }

    /// `source` just before (or after) `target`; nil when either is not a reviewed page of the same notebook or
    /// nothing would change.
    public static func moving(_ source: PageID, relativeTo target: PageID, after: Bool, in pages: [PageRecord]) -> PageMove? {
        guard source != target, let from = pages.first(where: { $0.id == source }), from.status == .reviewed else { return nil }
        let expected = pages.filter { $0.notebookID == from.notebookID && $0.status == .reviewed }.map(\.id)
        var ordered = expected.filter { $0 != source }
        guard let index = ordered.firstIndex(of: target) else { return nil }
        ordered.insert(source, at: index + (after ? 1 : 0))
        return ordered == expected ? nil : PageMove(notebookID: from.notebookID, expected: expected, ordered: ordered)
    }

    /// `pages` (in page order) with the move made, still in page order. Throws as the store does for a stale order.
    public func applied(to pages: [PageRecord]) throws -> [PageRecord] {
        let slots = Dictionary(uniqueKeysWithValues: try ReviewedPageOrder.assignments(
            in: pages, notebookID: notebookID, expected: expected, ordered: ordered).map { ($0.id, $0.order) })
        var moved = pages
        for i in moved.indices { if let slot = slots[moved[i].id] { moved[i].order = slot } }
        let position = Dictionary(uniqueKeysWithValues: pages.enumerated().map { ($1.id, $0) })
        return moved.sorted { a, b in a.order == b.order ? position[a.id, default: 0] < position[b.id, default: 0] : a.order < b.order }
    }
}

enum ReviewedPageOrder {
    static func assignments(in pages: [PageRecord], notebookID: UUID, expected: [PageID], ordered: [PageID]) throws -> [(id: PageID, order: Int)] {
        let expectedIDs = Set(expected)
        guard expectedIDs.count == expected.count, ordered.count == expected.count, Set(ordered) == expectedIDs else {
            throw PageOrderError.invalidPermutation
        }
        let reviewed = pages.filter { $0.notebookID == notebookID && $0.status == .reviewed }
        guard reviewed.map(\.id) == expected else { throw PageOrderError.staleOrder }
        guard expected != ordered else { return [] }
        let slots = reviewed.map(\.order)
        guard Set(slots).count == slots.count else { throw PageOrderError.duplicateSlots }
        return ordered.enumerated().compactMap { index, id in
            expected[index] == id ? nil : (id, slots[index])
        }
    }
}

/// The remaining notebooks and the library files safe to remove after a successful deletion.
public struct LibraryRemoval: Sendable {
    public let notebooks: [Notebook]
    public let unusedImages: Set<String>

    /// Used for the confirmation preview, then checked again against the store in the deletion transaction.
    public static func unusedImages(notebookID: UUID?, expectedPages: Set<PageID>, notebooks: [Notebook],
                                    pages: [PageRecord]) throws -> Set<String> {
        if let notebookID {
            guard notebooks.contains(where: { $0.id == notebookID }),
                  Set(pages.filter { $0.notebookID == notebookID }.map(\.id)) == expectedPages else {
                throw PageOrderError.staleOrder
            }
        } else {
            guard expectedPages.count == 1, pages.contains(where: { expectedPages.contains($0.id) }) else {
                throw PageOrderError.staleOrder
            }
        }
        var removed = Set<String>(), kept = Set<String>()
        for page in pages {
            let files = [page.imageFile, page.sourceImage, page.prep?.file].compactMap { $0 }
            if expectedPages.contains(page.id) { removed.formUnion(files) } else { kept.formUnion(files) }
        }
        return removed.subtracting(kept)
    }
}

extension PageRecord {
    static func moved(id: PageID, from: UUID, to: UUID, notebooks: [Notebook], pages: [PageRecord]) throws -> PageRecord {
        guard from != to, notebooks.contains(where: { $0.id == to }),
              var page = pages.first(where: { $0.id == id && $0.notebookID == from }),
              let last = pages.map(\.order).max(), last < Int.max else { throw PageOrderError.staleOrder }
        page.notebookID = to
        page.order = last + 1
        return page
    }
}

/// The parts of an unfinished page tied to its crop. Line and day notes survive a new reading.
public struct PageReading: Sendable {
    public var page: PageRecord
    public var outputs: [ReaderOutput] = []
    public var corrections: [CorrectionRecord] = []
    public var edits: [LineEdit] = []
    public var words: [WordBox] = []
    public var lines: [Int: NormalizedRect] = [:]
    /// A retake: the page takes a new photo, so its `sourceImage` may change. Otherwise a changed photo means a stale copy.
    public var newPhoto = false

    public init(page: PageRecord) { self.page = page }

    func validate(against current: PageRecord?) throws {
        guard let current, current.status != .reviewed, page.status != .reviewed,
              current.notebookID == page.notebookID, newPhoto || current.sourceImage == page.sourceImage,
              outputs.allSatisfy({ $0.pageID == page.id }), corrections.allSatisfy({ $0.pageID == page.id }),
              edits.allSatisfy({ $0.pageID == page.id }) else { throw ReaderFailure("The page has changed. Reopen it and try again.") }
    }
}

/// Persistence for the library. `save` inserts or replaces by identity.
public protocol PageStore: Sendable {
    func pages() async throws -> [PageRecord]
    /// Inserts or replaces a page. An existing page keeps its notebook and position even when saved from a stale copy.
    func save(_ page: PageRecord) async throws
    /// Compares the complete reviewed order in one notebook with `expected`, then assigns its existing slots to
    /// the IDs in `ordered` and refreshes the derived days in the same operation.
    func reorderReviewedPages(notebookID: UUID, expected: [PageID], ordered: [PageID]) async throws
    /// Appends the page to another notebook and refreshes days atomically. Rejects a stale source or destination.
    func movePage(id: PageID, from: UUID, to: UUID) async throws -> PageRecord
    /// Removes a whole notebook with exactly the confirmed pages, or one page if `notebookID` is nil.
    /// Refreshes days and replaces the last notebook with a fresh empty one in the same transaction.
    func removeFromLibrary(notebookID: UUID?, expectedPages: Set<PageID>) async throws -> LibraryRemoval
    /// Deletes the page with its reader outputs, corrections, line edits, word boxes and line comments.
    /// Day comments stay. The image file stays; remove it with `ImageLibrary.delete`. A missing page does nothing.
    func deletePage(id: PageID) async throws

    /// Replace the readings of an unfinished page or spread in one transaction, keeping notes.
    func replaceReadings(_ readings: [PageReading]) async throws
    /// Publish the saved reading and discard any obsolete second reader together.
    func finishReading(_ id: PageID, keepingSecond: Bool) async throws
    /// Latest output per role wins on save.
    func readerOutputs(for page: PageID) async throws -> [ReaderOutput]
    func save(_ output: ReaderOutput) async throws
    /// Removes every role's output for the page, e.g. before reading it again.
    func deleteReaderOutputs(for page: PageID) async throws

    func corrections() async throws -> [CorrectionRecord]
    func save(_ correction: CorrectionRecord) async throws
    /// For undo.
    func deleteCorrection(id: UUID) async throws
    /// One change to a page's answers in one transaction: deletes, then saves, then the line edit, all or nothing (a
    /// whole-line edit replaces earlier fixes; Accept All saves many).
    func changeCorrections(deleting: [UUID], saving: [CorrectionRecord], edit: LineEdit?) async throws

    /// The page's line edits in the order first saved, to replay when an unfinished page is reopened.
    func lineEdits(for page: PageID) async throws -> [LineEdit]
    func save(_ edit: LineEdit) async throws

    /// Replaces the page's word boxes; returned in the order saved (reading order).
    func saveWordBoxes(_ boxes: [WordBox], for page: PageID) async throws
    func wordBoxes(for page: PageID) async throws -> [WordBox]
    /// Replaces the page's line boxes from the grounding model, keyed by transcript line. None stored: never boxed by the model.
    func saveLineBoxes(_ boxes: [Int: NormalizedRect], for page: PageID) async throws
    func lineBoxes(for page: PageID) async throws -> [Int: NormalizedRect]

    func comments() async throws -> [Comment]
    func save(_ comment: Comment) async throws
    func deleteComment(id: UUID) async throws

    func glossary() async throws -> [GlossaryEntry]
    func save(_ entry: GlossaryEntry) async throws
    func deleteGlossaryEntry(id: UUID) async throws

    /// In dismissal order; dismissing the same suggestion again keeps one.
    func dismissedSuggestions() async throws -> [DismissedSuggestion]
    func dismiss(_ suggestion: DismissedSuggestion) async throws

    /// In creation order. The library always has at least one notebook.
    func notebooks() async throws -> [Notebook]
    func createNotebook(name: String) async throws -> Notebook
    /// Renaming a missing notebook does nothing.
    func renameNotebook(id: UUID, to name: String) async throws

    func profile() async throws -> JournalProfile
    func save(_ profile: JournalProfile) async throws

    func days() async throws -> [JournalDocument]
    /// Replaces all documents with a fresh `JournalDocument.assemble` result.
    func replaceDays(_ documents: [JournalDocument]) async throws
}
