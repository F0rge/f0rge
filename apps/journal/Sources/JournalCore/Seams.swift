import Foundation

// Interfaces for phase 2. Adapters live in Readers/ (Ollama, OpenRouter, Codex, Claude, Vision)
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
}

/// A word found on the page image, with the index of the detected line it belongs to (reading order).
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

/// On-device text detection (Apple Vision) giving word boxes for the zoom view.
public protocol WordBoxDetector: Sendable {
    /// Words in reading order; rects are normalized with a top-left origin.
    func detect(image: URL) async throws -> [WordBox]
}

public enum PageStatus: String, Sendable, Hashable, Codable {
    case queued, toReview, reviewed
}

/// An imported page. `transcript` is the reviewed text in reader format (`ParsedPage.text`).
public struct PageRecord: Sendable, Hashable, Codable, Identifiable {
    public var id: PageID
    /// Position in the journal, for day assembly.
    public var order: Int
    /// Page crop, relative to the library folder.
    public var imageFile: String
    public var type: PageType
    public var status: PageStatus
    public var transcript: String?
    public var importedAt: Date

    public init(id: PageID = UUID(), order: Int, imageFile: String, type: PageType = .daily, status: PageStatus = .queued,
                transcript: String? = nil, importedAt: Date = Date()) {
        self.id = id
        self.order = order
        self.imageFile = imageFile
        self.type = type
        self.status = status
        self.transcript = transcript
        self.importedAt = importedAt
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
        case day(JournalDate)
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

/// Persistence for the library. `save` inserts or replaces by identity.
public protocol PageStore: Sendable {
    func pages() async throws -> [PageRecord]
    func save(_ page: PageRecord) async throws

    /// Latest output per role wins on save.
    func readerOutputs(for page: PageID) async throws -> [ReaderOutput]
    func save(_ output: ReaderOutput) async throws

    func corrections() async throws -> [CorrectionRecord]
    func save(_ correction: CorrectionRecord) async throws
    /// For undo.
    func deleteCorrection(id: UUID) async throws

    func lineEdits(for page: PageID) async throws -> [LineEdit]
    func save(_ edit: LineEdit) async throws

    /// Replaces the page's word boxes; returned in the order saved (reading order).
    func saveWordBoxes(_ boxes: [WordBox], for page: PageID) async throws
    func wordBoxes(for page: PageID) async throws -> [WordBox]

    func comments() async throws -> [Comment]
    func save(_ comment: Comment) async throws
    func deleteComment(id: UUID) async throws

    func glossary() async throws -> [GlossaryEntry]
    func save(_ entry: GlossaryEntry) async throws
    func deleteGlossaryEntry(id: UUID) async throws

    func profile() async throws -> JournalProfile
    func save(_ profile: JournalProfile) async throws

    func days() async throws -> [JournalDocument]
    /// Replaces all documents with a fresh `JournalDocument.assemble` result.
    func replaceDays(_ documents: [JournalDocument]) async throws
}
