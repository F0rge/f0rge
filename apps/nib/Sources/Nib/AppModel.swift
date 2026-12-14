import AppKit
import Foundation
import NibCore
import UniformTypeIdentifiers

enum Section: Hashable {
    case review, days, glossary, importer, settings
    case notebook(Notebook)

    var title: String {
        switch self {
        case .review: "To review"
        case .days: "Days"
        case .glossary: "Glossary"
        case .importer: "Import"
        case .settings: "Settings"
        case let .notebook(notebook): notebook.name
        }
    }

    /// Sections with a list column between the sidebar and the detail.
    var hasList: Bool {
        switch self {
        case .review, .days, .glossary, .notebook: true
        case .importer, .settings: false
        }
    }
}

enum SettingsTab: String, CaseIterable { case readers = "Readers", journal = "Journal", storage = "Storage" }

/// One Import row: a photo waiting to be cut into pages, or one page moving through reading.
struct ImportItem: Identifiable {
    /// `preparing`: a photo not cut yet, or a page waiting for or in Prepare; `importFailed`: a photo that could not be
    /// cut. `held`: its preparation asked for a retake, so it is not read. `waiting`: not read (Read on import is off).
    /// `offline`: no reader is available; the page waits for one.
    enum Status: Equatable { case preparing, importFailed(String), held, queued, reading, ready, waiting, failed(String), offline }

    /// The page; for a photo not cut yet, the row's own id.
    let id: UUID
    var status: Status
    var batchID: UUID
    /// The photo's file name, for photos imported this launch.
    var file: String?
    /// When reading started, for the elapsed time.
    var started: Date?
    /// Bumped when the page image is cut again, so thumbnails reload.
    var revision = 0
}

/// One import (a drop, Choose Photos, iPhone photos, a launch import) into one notebook, or the pages a past launch
/// left unread (`started` nil).
struct ImportBatch: Identifiable {
    let id = UUID()
    let notebookID: UUID
    var started: Date?
    /// Photos in the import; 0 when it is made of pages (left unread, or cut again).
    var photos = 0
}

/// Reader accounts in Settings › Readers.
enum Account: Hashable { case claudeSubscription, claudeKey, codex, ollama, openRouter }

/// The app's state and actions, shared by the window, the menus and Settings.
@Observable @MainActor
final class AppModel {
    enum Load { case loading, failed(String), ready }

    private let makeServices: @Sendable () async throws -> AppServices
    private(set) var services: AppServices?
    private(set) var load: Load = .loading
    weak var undoManager: UndoManager?

    var section: Section = .review {
        didSet {
            if oldValue != section {
                finishJournalNote()
                journalPassage = nil
            }
            // A page move is undone from Days only: elsewhere ⌘Z would move pages you cannot see.
            if !showsDays { undoManager?.removeAllActions(withTarget: pageOrderUndoTarget) }
        }
    }
    var sidebarShown = true
    var listShown = true
    var inspectorShown = true
    /// The page strip under Days.
    var stripShown = true

    var pages: [PageRecord] = [] { didSet { invalidateCaches() } }
    var outputs: [PageID: [ReaderOutput]] = [:] { didSet { invalidateCaches() } }
    private(set) var profile: JournalProfile = .default { didSet { invalidateCaches() } }
    private(set) var glossary: [GlossaryEntry] = [] { didSet { invalidateCaches() } }
    var corrections: [CorrectionRecord] = []
    private(set) var comments: [Comment] = []
    private(set) var days: [JournalDocument] = []
    private(set) var suggestions: [GlossarySuggestion] = []
    private var dismissed: Set<DismissedSuggestion> = []
    /// Line comment → the day its line belongs to.
    private var lineCommentDays: [UUID: String] = [:]
    private(set) var notebooks: [Notebook] = []
    private(set) var currentNotebookID = Notebook.defaultID
    let libraryPrompts = LibraryPrompts()
    private(set) var managingLibrary = false
    private(set) var removingPages: Set<PageID> = []
    var error: String?
    /// Store writes run one after another, in the order issued.
    @ObservationIgnored private var lastWrite: Task<Void, Never>?
    @ObservationIgnored private let journalUndoTarget = NSObject()
    /// Page moves undo apart from everything else, so leaving Days can drop them.
    @ObservationIgnored let pageOrderUndoTarget = NSObject()
    @ObservationIgnored private var unknownCache: (marks: [(page: PageRecord, line: Int)], count: Int)?
    @ObservationIgnored private var openCountCache: [PageID: Int] = [:]
    @ObservationIgnored private var pageNumberCache: [PageID: Int]?

    // Readers and import
    var accounts: [Account: ReaderStatus] = [:]
    var ollamaModels: [(name: String, size: Int64)] = []
    /// Import's rows, oldest batch first.
    var queue: [ImportItem] = []
    /// Oldest first.
    var batches: [ImportBatch] = []
    /// Photos waiting to be cut, in import order: one loop cuts them one at a time (`importFiles`).
    @ObservationIgnored var pendingPhotos: [(item: UUID, url: URL, temporary: Bool, replacing: PageID?)] = []
    /// The photo being cut now.
    var cuttingID: UUID?
    /// Pages waiting for Prepare, in order, and whether each is read once prepared (`prepare`).
    var prepareQueue: [(id: PageID, read: Bool)] = []
    /// The page Prepare is working on, and the AI round it is in (0 while only the tools run).
    var preparing: (id: PageID, round: Int)?
    @ObservationIgnored var prepareTask: Task<Void, Never>?
    /// The current page's preparation: cancelled when that page is removed, cut again or its readings are replaced.
    @ObservationIgnored var prepareJob: Task<Void, Never>?
    /// The held page Retake with iPhone was clicked for, and when (`pendingRetake`).
    var retakePageID: PageID? { didSet { retakeAsked = .now } }
    @ObservationIgnored var retakeAsked = Date.distantPast
    /// A held page whose retake photo is being cut: Read Anyway and prep changes wait for it.
    var retakeArriving: PageID?
    /// A retake that could not replace its held page (it was a spread), for one line on Import.
    var retakeNote: String?
    /// Unreviewed pages with a line edit (corrections are in `corrections`): review work Prepare Earlier Pages keeps.
    var editedPages: Set<PageID> = []
    /// Spread pages whose files Adjust Split is rewriting: nothing else may read, reset or remove them meanwhile.
    var recutting: Set<PageID> = []
    /// One reversible adjustment, until the new pages are edited or replaced.
    var lastSplit: [PageReading] = []
    @ObservationIgnored let splitUndoTarget = NSObject()
    /// How long each page read this launch took, for the batches' time left.
    var readDurations: [TimeInterval] = []
    /// Choose Photos… and ⌘O; any other import drops a pending retake.
    var showImporter = false { didSet { if showImporter { retakePageID = nil } } }
    @ObservationIgnored var readingTask: Task<Void, Never>?
    var retryScheduled = false
    private var launchImported = false

    // Review
    var selectedPageID: PageID?
    /// A reviewed page reopened with Edit, listed alongside the pages to review.
    var editingPageID: PageID?
    private(set) var session: ReviewSession?
    private(set) var sessionError: String?
    var doneNote: (done: String, next: String?)?
    /// Stored word and line boxes per page, as loaded or last saved.
    var boxCache: [PageID: PageBoxes] = [:]
    /// Pages waiting for the grounding model, one at a time (`locateBoxes`).
    var boxQueue: [PageID] = []
    /// Works through `boxQueue`; cancelled when the Word boxes setting changes.
    var boxTask: Task<Void, Never>?
    /// Ollama was down: the queue waits for the 60 s box timer.
    var boxRetryScheduled = false
    /// The model is not installed: nothing is located until the Word boxes setting changes or the next launch.
    var boxModelMissing = false
    /// Pages located (found boxes or not) or failed this launch, so they are not asked again until relaunch.
    var boxesTried: Set<PageID> = []
    /// Signifier example crops around grounded marks, by page and line.
    var markRects: [PageID: [Int: NormalizedRect]] = [:]
    /// Lines whose mark was asked for on its own (`markRect`) this launch, by page.
    var marksTried: [PageID: Set<Int>] = [:]
    /// Reviewed pages whose lines `markRect` or `locateWord` is boxing now.
    var anchoring: Set<PageID> = []
    /// The page the pipeline is locating now and how many of its doubts are asked for (`boxStatus`).
    var locating: (id: PageID, done: Int, total: Int)?
    /// Pages whose boxes failed this launch: an Ollama error, or no line could be boxed.
    var boxesFailed: Set<PageID> = []
    /// `locateWord` results by page and `wordKey`, nil when the model did not find the word; kept for this launch.
    var wordRects: [PageID: [String: NormalizedRect?]] = [:]
    /// `locateWord` calls in flight.
    var placingOnDemand = 0
    /// Lines edited as a whole this launch (`commitLineEdit`), as "page/line": the edit replaced their word fixes, so
    /// undo and redo of those fixes leave them alone.
    var wholeLineEdits: Set<String> = []
    /// Names of the readers reading a page now ("Claude"); empty when none is.
    var readingWith: [String] = []
    /// Pages queued for reading since the readers and the box queue were last idle (`readingProgress`).
    var readingRun: Set<PageID> = []
    /// This launch's reads by page: phase, timing, reasoning and numbers. Memory only, never logged.
    var readTraces: [PageID: ReadTrace] = [:]
    /// The page Show Reasoning… is showing.
    var reasoningPageID: PageID?

    // Days and Glossary
    var selectedDayID: String?
    var journalMode: JournalMode = .days
    var journalPageID: PageID?
    var journalPassage: Comment.Anchor?
    var journalNoteDraft: JournalNoteDraft?
    @ObservationIgnored var journalNoteText = ""
    var selectedGlossary: String?

    // Settings
    var settingsTab: SettingsTab = .readers
    var signifierSheet: SignifierDraft?
    /// The page whose spread the Adjust Split sheet cuts again.
    var splitPageID: PageID?

    init(makeServices: @escaping @Sendable () async throws -> AppServices) {
        self.makeServices = makeServices
    }

    // MARK: Loading

    func start() async {
        guard services == nil else { return }
        await reload()
        if services?.usesLiveAccounts == true {
            Task.detached(priority: .utility) { CLIRunner.removeStaleScratchDirectories() }
        }
    }

    func reload() async {
        load = .loading
        do {
            let s: AppServices
            if let existing = services { s = existing } else { s = try await makeServices() }
            services = s
            pages = try await s.store.pages()
            profile = try await s.store.profile()
            glossary = try await s.store.glossary()
            corrections = try await s.store.corrections()
            comments = try await s.store.comments()
            days = try await s.store.days()
            // The stored days are a cache: rebuild them when the rules changed (days now run within a notebook).
            let fresh = JournalDocument.days(from: pages, profile: profile)
            if fresh != days {
                days = fresh
                try await s.store.replaceDays(fresh)
            }
            notebooks = try await s.store.notebooks()
            dismissed = Set(try await s.store.dismissedSuggestions())
            let stored = UserDefaults.standard.string(forKey: "notebook").flatMap(UUID.init)
            currentNotebookID = notebooks.first { $0.id == stored }?.id ?? notebooks.first?.id ?? Notebook.defaultID
            for page in pages where page.status != .reviewed {
                outputs[page.id] = try await s.store.readerOutputs(for: page.id)
                if try await !s.store.lineEdits(for: page.id).isEmpty { editedPages.insert(page.id) }
            }
            refreshDerived()
            load = .ready
            if selectedPageID == nil { selectedPageID = reviewPages.first?.id }
            if selectedDayID == nil { selectedDayID = dayList.first?.id }
            if let id = selectedPageID { await openPage(id) }
            requeue()
            locateMissingBoxes()
            if !s.launchImports.isEmpty, !launchImported {
                launchImported = true
                importFiles(s.launchImports, temporary: s.launchImportsAreTemporary)
            }
        } catch {
            log.error("Library failed to open: \(Self.message(error), privacy: .private)")
            load = .failed(Self.message(error))
        }
    }

    static func message(_ error: any Error) -> String {
        (error as? LocalizedError)?.errorDescription ?? String(describing: error)
    }

    func refreshDerived() {
        suggestions = Glossary(glossary).suggestions(from: corrections).filter { !dismissed.contains(DismissedSuggestion($0)) }
        lineCommentDays = [:]
        for c in comments { if case let .line(page, line) = c.anchor { lineCommentDays[c.id] = dayID(page: page, line: line) } }
    }

    /// Runs a store write after the ones issued before it; failures surface as an alert instead of being lost.
    func write(_ work: @escaping @Sendable (any PageStore) async throws -> Void) {
        guard let store = services?.store else { return }
        let previous = lastWrite
        lastWrite = Task {
            await previous?.value
            do { try await work(store) } catch { self.error = Self.message(error) }
        }
    }

    func flushWrites() async { await lastWrite?.value }

    /// Values that parse every page are cached until pages, readings, profile or glossary change.
    private func invalidateCaches() {
        unknownCache = nil
        openCountCache = [:]
        pageNumberCache = nil
    }

    /// The page as readers, word boxes, Review and Days see it: the prepared copy, else the crop.
    func imageURL(_ page: PageRecord) -> URL? { try? services?.images.url(for: page.readFile) }
    /// The page crop as shot.
    func asShotURL(_ page: PageRecord) -> URL? { try? services?.images.url(for: page.imageFile) }
    func page(_ id: PageID) -> PageRecord? { pages.first { $0.id == id } }

    /// The in-memory copy of a saved page. Like `PageStore.save`, it keeps the page's position: a copy taken before a
    /// reorder (an open Review session) must not move it back.
    func setPage(_ page: PageRecord) {
        guard let i = pages.firstIndex(where: { $0.id == page.id }) else { return }
        var updated = page
        updated.order = pages[i].order
        updated.notebookID = pages[i].notebookID
        pages[i] = updated
    }

    /// "Page N" everywhere: the page's place in its own notebook, from 1. `order` runs across notebooks.
    func pageNumber(_ page: PageRecord) -> Int {
        _ = pages // read even on a cache hit, so labels redraw when pages change
        if pageNumberCache == nil {
            var counts: [UUID: Int] = [:], numbers: [PageID: Int] = [:]
            for p in pages {
                counts[p.notebookID, default: 0] += 1
                numbers[p.id] = counts[p.notebookID]
            }
            pageNumberCache = numbers
        }
        return pageNumberCache?[page.id] ?? 0
    }

    // MARK: Lists and counts

    var reviewPages: [PageRecord] {
        pages.filter { ($0.status == .toReview || $0.id == editingPageID) && !recutting.contains($0.id) }
    }

    /// Open doubts per page for the list badges; the open page counts live.
    func openCount(_ page: PageRecord) -> Int {
        if let session, session.page.id == page.id { return session.open.count }
        _ = (pages, outputs, glossary) // read even on a cache hit, so the badge redraws when they change
        if let n = openCountCache[page.id] { return n }
        let n = output(page.id, .main).map { makeReview(page: page, main: $0, second: output(page.id, .second)).doubts.count } ?? 0
        openCountCache[page.id] = n
        return n
    }

    func output(_ page: PageID, _ role: ReaderRole) -> ReaderOutput? { outputs[page]?.first { $0.role == role } }

    func snippet(_ page: PageRecord) -> String {
        ParsedPage(parsing: pageText(page), profile: profile).lines.first { $0.kind != .heading }?.text ?? ""
    }

    /// The reviewed transcript, else the main reading.
    func pageText(_ page: PageRecord) -> String { page.transcript ?? output(page.id, .main)?.text ?? "" }

    /// Newest first; a notebook section shows only that notebook's days.
    var dayList: [JournalDocument] {
        guard case let .notebook(notebook) = section else { return days.reversed() }
        let ids = Set(pages.filter { $0.notebookID == notebook.id }.map(\.id))
        return days.filter { $0.pageIDs.contains(where: ids.contains) }.reversed()
    }

    // MARK: Notebooks

    var currentNotebook: Notebook? { notebooks.first { $0.id == currentNotebookID } }

    func setNotebook(_ id: UUID) {
        guard notebooks.contains(where: { $0.id == id }) else { return }
        currentNotebookID = id
        UserDefaults.standard.set(id.uuidString, forKey: "notebook")
    }

    /// `target`: new pages go into it (Import's notebook menu); otherwise it opens (the sidebar's +).
    func createNotebook(_ name: String, target: Bool) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        manageLibrary { store in
            let notebook = try await store.createNotebook(name: name)
            self.notebooks.append(notebook)
            if target { self.setNotebook(notebook.id) } else { self.section = .notebook(notebook) }
        }
    }

    func renameNotebook(_ notebook: Notebook, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name != notebook.name, let index = notebooks.firstIndex(of: notebook) else { return }
        manageLibrary { store in
            try await store.renameNotebook(id: notebook.id, to: name)
            self.notebooks[index].name = name
            if self.section == .notebook(notebook) { self.section = .notebook(self.notebooks[index]) }
        }
    }

    /// Wait for pending edits and only change the UI after the store commits. Hold the reading queue so a
    /// waiting page cannot start while it is being moved or deleted.
    private func manageLibrary(pages ids: Set<PageID> = [], removing: Bool = false,
                               _ work: @escaping @MainActor (any PageStore) async throws -> Void) {
        guard !managingLibrary, let store = services?.store else { return }
        // The current page and the one just before it determine Review’s date checks.
        let open = selectedPageID.flatMap(page)
        let refreshReview = open.map { page in
            page.status == .toReview && (ids.contains(page.id) || previousPage(of: page).map { ids.contains($0.id) } == true)
        } ?? false
        if removing || !ids.isEmpty {
            // An active reader can also hold examples and corrections from other pages for retries.
            let busy = queue.contains { $0.status == .reading && (ids.contains($0.id) || (removing && !ids.isEmpty)) }
            guard cuttingID == nil, recutting.isDisjoint(with: ids), !busy else {
                error = "Wait for Nib to finish preparing photos or reading pages, then try again."
                return
            }
            if refreshReview, let session, session.commentingLine != nil || session.editingLine != nil ||
                session.word != nil || session.selected != nil {
                error = "Finish editing in Review before changing these pages."
                return
            }
            finishJournalNote()
        }
        managingLibrary = true
        if removing { removingPages = ids }
        let previous = lastWrite
        lastWrite = Task {
            await previous?.value
            defer {
                removingPages = []
                managingLibrary = false
                if queue.contains(where: { $0.status == .queued }) { pump() }
            }
            do {
                try await work(store)
                if refreshReview, let id = open?.id, selectedPageID == id, page(id) != nil {
                    undoManager?.removeAllActions(withTarget: self)
                    await openPage(id)
                }
            } catch { self.error = Self.message(error) }
        }
    }

    func movePage(_ page: PageRecord, to notebook: Notebook) {
        manageLibrary(pages: [page.id]) { [self] store in
            let moved = try await store.movePage(id: page.id, from: page.notebookID, to: notebook.id)
            discardSplitUndo(for: moved.id)
            pages.removeAll { $0.id == moved.id }
            pages.append(moved)
            if session?.page.id == moved.id { session?.page = moved }
            // Import batches each belong to one notebook. Preserve the row's progress in its new home.
            if let i = queue.firstIndex(where: { $0.id == moved.id }) {
                let batch = ImportBatch(notebookID: notebook.id, started: Date())
                batches.append(batch)
                queue[i].batchID = batch.id
                dropEmptyBatches()
            }
            refreshLibrarySelection()
        }
    }

    private func refreshLibrarySelection() {
        undoManager?.removeAllActions(withTarget: pageOrderUndoTarget)
        days = JournalDocument.days(from: pages, profile: profile)
        refreshDerived()
        journalPassage = nil
        if let id = journalPageID, !journalPages.contains(where: { $0.id == id }) { journalPageID = nil }
        if let id = journalPageID, selectedJournalDay?.pageIDs.contains(id) != true {
            selectedDayID = dayID(page: id, line: 0)
        }
        restoreJournalSelection()
    }

    /// Add Pages (sidebar, ⌘O): opens Import, aimed at the notebook on show; ⌘O also opens the file chooser.
    func addPages(choosing: Bool = false) {
        retakePageID = nil
        if case let .notebook(notebook) = section { setNotebook(notebook.id) }
        section = .importer
        if choosing { showImporter = true }
    }

    func notebookName(_ page: PageRecord) -> String? {
        notebooks.count > 1 ? notebooks.first { $0.id == page.notebookID }?.name : nil
    }

    // MARK: Review

    func select(page id: PageID?) {
        guard let id, id != session?.page.id, !recutting.contains(id) else { return }
        selectedPageID = id
        Task { await openPage(id) }
    }

    func stepPage(_ delta: Int) {
        switch section {
        case .days, .notebook:
            let list = dayList
            guard let i = list.firstIndex(where: { $0.id == selectedDayID }), list.indices.contains(i + delta) else { return }
            selectedDayID = list[i + delta].id
        default:
            let list = reviewPages
            guard let i = list.firstIndex(where: { $0.id == selectedPageID }), list.indices.contains(i + delta) else { return }
            select(page: list[i + delta].id)
        }
    }

    func canStep(_ delta: Int) -> Bool {
        switch section {
        case .days, .notebook:
            guard let i = dayList.firstIndex(where: { $0.id == selectedDayID }) else { return false }
            return dayList.indices.contains(i + delta)
        case .review:
            guard let i = reviewPages.firstIndex(where: { $0.id == selectedPageID }) else { return false }
            return reviewPages.indices.contains(i + delta)
        default: return false
        }
    }

    /// Closes the page open in Review, e.g. before its image is cut again.
    func closeSession() {
        session = nil
        sessionError = nil
        selectedPageID = nil
    }

    /// Resume even an uncommitted draft when a replacement crop could not be saved.
    func restoreSession(_ previous: ReviewSession?, for id: PageID) {
        guard selectedPageID == nil else { return }
        guard let previous, previous.page.id == id else { select(page: id); return }
        session = previous
        selectedPageID = id
    }

    func openPage(_ id: PageID) async {
        guard let services, let page = page(id) else { session = nil; return }
        sessionError = nil
        if session?.page.id != id { session = nil }
        let main = page.status == .reviewed
            ? ReaderOutput(pageID: id, role: .main, readerName: "", text: page.transcript ?? "")
            : output(id, .main)
        guard let main, page.status != .queued else {
            sessionError = "This page has not been read yet."
            return
        }
        // Stored boxes only: the pipeline locates them after reading, and they attach here when ready.
        let boxes = await storedBoxes(id)
        let edits = (try? await services.store.lineEdits(for: id)) ?? []
        guard selectedPageID == id, !recutting.contains(id), let current = self.page(id), current.readFile == page.readFile else { return }
        var review = makeReview(page: current, main: main, second: current.status == .reviewed ? nil : output(id, .second))
        review.attach(services.locator() == nil ? PageBoxes() : boxCache[id] ?? boxes)
        let session = ReviewSession(page: current, review: review, imageURL: imageURL(page))
        // An unfinished page keeps the line edits, answers and word fixes of an earlier sitting; a reviewed page's
        // transcript already holds them.
        var unflaggedMarks: [Int: String] = [:]
        for (i, line) in session.parsed.lines.enumerated() where line.kind != .heading && session.markDoubt(line: i) == nil {
            unflaggedMarks[i] = line.marks
        }
        let restored = LineMerge.restore(corrections.filter { $0.pageID == id }, edits: edits,
                                         doubts: session.doubts.map(\.restoreKey),
                                         reviewed: page.status == .reviewed, unflaggedMarks: unflaggedMarks)
        session.markFixes = restored.markFixes
        for (line, text) in restored.edits where session.parsed.lines.indices.contains(line) { session.edits[line] = text }
        for (i, c) in restored.settled { session.settled[session.doubts[i].id] = .init(final: c.final, correctionID: c.id) }
        for c in restored.fixes where session.parsed.lines.indices.contains(c.line) { session.wordFixes[c.line, default: [:]][c.tokens] = c }
        session.selected = nil
        self.session = session
    }

    private func previousPage(of page: PageRecord) -> PageRecord? {
        pages.last { $0.notebookID == page.notebookID && $0.order < page.order }
    }

    func makeReview(page: PageRecord, main: ReaderOutput, second: ReaderOutput?) -> ReviewBuild {
        let mainPage = ParsedPage(parsing: main.text, profile: profile)
        if page.status == .reviewed {
            return ReviewBuild(parsed: mainPage, fixes: [], items: [], secondName: nil)
        }
        let previous = previousPage(of: page)
        let previousHeading = previous.flatMap { ParsedPage(parsing: pageText($0), profile: profile).lastHeading }
        let result = Doubt.review(main: mainPage, second: second.map { ParsedPage(parsing: $0.text, profile: profile) },
                                  glossary: Glossary(glossary), previousHeading: previousHeading)
        return ReviewBuild(parsed: result.page, fixes: result.fixes, items: result.items, secondName: second?.readerName,
                           mainName: main.readerName)
    }

    /// The rows to store for a page: the line anchors the model used, then a tight box for each doubtful word and
    /// line-start mark it found (a mark's text is empty). Insertions and anything it could not find store nothing.
    /// - Throws: `LocatorError` (see its cases for retry), so the caller keeps what is stored.
    nonisolated static func locate(_ items: [ReviewItem], page: ParsedPage, locator: any BoxLocator, image: URL,
                                   progress: @escaping @Sendable (Int) -> Void = { _ in }) async throws -> PageBoxes {
        let targets = items.filter { $0.kind == .mark || ($0.kind == .words && !$0.tokens.isEmpty) }
        let flags = targets.map {
            $0.kind == .mark ? DoubtFlag(line: $0.line, tokens: 0..<0, reason: .unknownSignifier)
                : DoubtFlag(line: $0.line, tokens: $0.tokens, reason: $0.reasons[0])
        }
        let located = try await locator.boxes(for: flags, page: page, image: image, lines: [:], progress: progress)
        var boxes = PageBoxes(lines: located.lines)
        boxes.words = zip(targets, located.doubts).compactMap { item, rect -> WordBox? in
            rect.map { WordBox(text: ReviewBuild.spanText(item, in: page), rect: $0, line: item.line) }
        }
        return boxes
    }

    /// The page's stored boxes, read once and cached.
    func storedBoxes(_ id: PageID) async -> PageBoxes {
        if let cached = boxCache[id] { return cached }
        guard let store = services?.store else { return PageBoxes() }
        let boxes = PageBoxes(lines: (try? await store.lineBoxes(for: id)) ?? [:], words: (try? await store.wordBoxes(for: id)) ?? [])
        if let cached = boxCache[id] { return cached } // the pipeline stored newer ones meanwhile
        guard page(id) != nil else { return PageBoxes() }
        boxCache[id] = boxes
        return boxes
    }

    func pick(_ doubt: ReviewDoubt) {
        guard let session else { return }
        session.selected = session.selected == doubt.id ? nil : doubt.id
        session.draft = session.settled[doubt.id]?.final ?? doubt.main
        session.word = nil
        session.focusedLine = nil
        session.commentingLine = nil
        if session.selected != nil { inspectorShown = true }
    }

    func moveSelection(_ delta: Int) {
        guard let session, !session.open.isEmpty else { return }
        let open = session.open
        let i = open.firstIndex { $0.id == session.selected } ?? (delta > 0 ? -1 : 0)
        let next = open[(i + delta + open.count) % open.count]
        session.selected = next.id
        session.draft = next.main
        session.word = nil
        session.focusedLine = nil
        session.commentingLine = nil
        inspectorShown = true
    }

    /// Click any word: its word box opens at once with the word to edit, while the photo pane finds it on the page
    /// (`locateWord`); a word it cannot find shows its line's crop. `insert`: the gap before shown word `index` (the
    /// line's crop only). An open doubt's word opens the doubt's own box.
    func openWord(line: Int, index: Int, insert: Bool = false) {
        guard let session else { return }
        let words = session.shownWords(line: line)
        guard insert ? index <= words.count : words.indices.contains(index) else { return }
        if !insert, let d = words[index].doubt { return pick(d) }
        let w = insert ? nil : words[index]
        let target = ReviewSession.WordTarget(line: line, index: index, tokens: w?.tokens, text: w?.text ?? "", insert: insert)
        session.selected = nil
        session.focusedLine = nil
        session.commentingLine = nil
        session.word = target
        session.draft = target.text
        session.wordRect = nil
        inspectorShown = true
        guard let tokens = target.tokens, !tokens.isEmpty else { session.findingWord = false; return }
        session.findingWord = true
        let id = session.page.id
        Task {
            let rect = await locateWord(page: id, line: line, tokens: tokens)
            guard self.session === session else { return }
            if session.word == target {
                session.wordRect = rect
                session.findingWord = false
            } else if let rect {
                // ↩ came first: the fix is stored already; it gets the box now.
                addBox(rect, page: id, line: line, tokens: tokens)
            }
        }
    }

    func closeWord() {
        session?.word = nil
        session?.findingWord = false
    }

    /// A box found after its word was fixed: added to the fix (or the line edit's correction) on those tokens.
    private func addBox(_ rect: NormalizedRect, page: PageID, line: Int, tokens: Range<Int>) {
        guard let i = corrections.lastIndex(where: { $0.pageID == page && $0.line == line && $0.tokens == tokens && $0.wordBox == nil
            && ($0.resolution == .typedUnflagged || $0.resolution == .unreadable) }) else { return }
        corrections[i].wordBox = rect
        let record = corrections[i]
        if let session, session.page.id == page, session.wordFixes[line]?[tokens]?.id == record.id { session.wordFixes[line]?[tokens] = record }
        write { store in try await store.save(record) }
    }

    /// ↩ in a clicked word's box: the fix (or insertion) goes in at once, through `fixWord`, with the box if found.
    /// A line edited as a whole takes it by position into its edit.
    private func commitWord(_ final: String) {
        guard let session, let t = session.word else { return }
        discardSplitUndo(for: session.page.id)
        let box = session.wordRect
        closeWord()
        let words = session.shownWords(line: t.line)
        if session.edits[t.line] == nil {
            let merged = words.compactMap { w in w.tokens.map { LineMerge.Word(w.text, tokens: $0, editable: w.doubt == nil) } }
            guard merged.count == words.count, let change = t.insert ? LineMerge.inserting(final, before: t.index, in: merged)
                    : LineMerge.replacing(t.index, with: final, in: merged) else { return }
            let box = change.tokens == t.tokens ? box : nil
            // A settled answer's words: the answer changes, it does not gain a fix on top.
            let near = t.insert ? [t.index - 1, t.index] : [t.index]
            if let d = near.compactMap({ words.indices.contains($0) ? words[$0].settled : nil }).first(where: { $0.tokens == change.tokens }) {
                resettle(d, to: change.text, box: box)
            } else {
                fixWord(line: t.line, tokens: change.tokens, to: change.text, box: box)
            }
            return
        }
        guard final != t.text, !final.isEmpty || !t.insert else { return }
        var texts = words.map(\.text)
        if t.insert { texts.insert(final, at: t.index) } else { texts[t.index] = final }
        session.edits[t.line] = texts.filter { !$0.isEmpty }.joined(separator: " ")
        commitLineEdit(t.line)
    }

    /// A settled answer changed from a word box: its record is replaced in place (`LineMerge.resettled`), so learning
    /// sees the new answer only; ⌘Z puts the old one back.
    private func resettle(_ d: ReviewDoubt, to final: String, box: NormalizedRect?) {
        guard let session, let id = session.settled[d.id]?.correctionID, let old = corrections.first(where: { $0.id == id }) else { return }
        replaceAnswer(page: session.page.id, doubt: d.id, with: LineMerge.resettled(old, final: final, box: box),
                      old: old, isMark: d.kind == .mark)
    }

    private func replaceAnswer(page: PageID, doubt: Int, with new: CorrectionRecord, old: CorrectionRecord, isMark: Bool) {
        if let i = corrections.firstIndex(where: { $0.id == new.id }) { corrections[i] = new }
        write { store in try await store.save(new) }
        if let session, session.page.id == page { session.settled[doubt] = .init(final: new.final, correctionID: new.id) }
        refreshDerived()
        undoManager?.registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.replaceAnswer(page: page, doubt: doubt, with: old, old: new, isMark: isMark) }
        }
        undoManager?.setActionName(isMark ? "Change Mark" : LineMerge.hasUnreadable(new.final) ? "Can't Read" : "Fix Word")
    }

    /// A mark can be corrected even when both readers agreed. Reuse an existing answer if the mark
    /// was flagged. Otherwise save it as a mark answer (no second reading), never as an inserted word.
    func changeMark(line: Int, to marks: String) {
        guard let session, session.parsed.lines.indices.contains(line), session.hasMarkSlot(line: line),
              marks != session.marksText(line), session.canUseMark(marks, line: line, profile: profile) else { return }
        discardSplitUndo(for: session.page.id)
        if let doubt = session.markDoubt(line: line) {
            resettle(doubt, to: marks, box: doubt.box)
            return
        }
        let original = session.parsed.lines[line].marks
        let fix = marks == original ? nil : CorrectionRecord(pageID: session.page.id, line: line, tokens: 0..<0,
                                                            mainReading: original, final: marks, resolution: .typed)
        setFix(page: session.page.id, line: line, tokens: nil, to: fix, replacing: session.markFixes[line], name: "Change Mark")
    }

    /// ↩: the typed word (main reading unless edited).
    func acceptDraft() {
        guard let session else { return }
        let final = LineMerge.typed(session.draft)
        if session.word != nil { return commitWord(final) }
        guard let d = session.selectedDoubt else { return }
        if d.kind == .mark, final.isEmpty, !session.canUseMark(final, line: d.line, profile: profile) { return }
        let resolution: Resolution = final == d.main ? .acceptedMain : final == d.second ? .choseSecond : .typed
        settle([d], finals: [final], resolution: resolution)
    }

    /// ⌥↩: the other reading; for an unknown mark with none, New Signifier.
    func acceptSecond() {
        guard let session, let d = session.selectedDoubt else { return }
        if let second = d.second {
            if d.kind == .mark, !session.canUseMark(second, line: d.line, profile: profile) { return }
            settle([d], finals: [second], resolution: .choseSecond)
        } else if d.offersNewSignifier {
            newSignifierFromUnknown()
        }
    }

    /// ⌘. Can't Read: the selected word becomes `[?]` (`Token.unreadable`), a mark the unknown symbol. Kept with its box,
    /// never teaches (no glossary suggestion, misread or example).
    func markUnreadable() {
        guard let session else { return }
        if session.word != nil { return commitWord(Token.unreadable) }
        guard let d = session.selectedDoubt else { return }
        settle([d], finals: [d.kind == .mark ? JournalProfile.unknownSymbol : Token.unreadable], resolution: .unreadable)
    }

    func acceptAll() {
        guard let session, !session.open.isEmpty else { return }
        // Accept All applies to untouched highlights. Keep an edit still in the word box.
        if session.hasWordDraft {
            acceptDraft()
            guard !session.hasWordDraft else { return } // A rejected mark edit is still awaiting a choice.
        } else if session.word != nil {
            closeWord()
        }
        let open = session.open
        guard !open.isEmpty else { return }
        settle(open, finals: open.map(\.main), resolution: .acceptAll)
    }

    /// Each settled word is saved at once; ⌘Z deletes the records again.
    private func settle(_ doubts: [ReviewDoubt], finals: [String], resolution: Resolution) {
        guard let session else { return }
        discardSplitUndo(for: session.page.id)
        var records: [CorrectionRecord] = []
        for (d, final) in zip(doubts, finals) {
            let record = CorrectionRecord(pageID: session.page.id, line: d.line, tokens: d.tokens, mainReading: d.main, secondReading: d.second,
                                          final: final, resolution: resolution, wordBox: d.box)
            session.settled[d.id] = .init(final: final, correctionID: record.id)
            records.append(record)
        }
        corrections += records
        let saved = records
        write { store in try await store.changeCorrections(deleting: [], saving: saved, edit: nil) }
        let last = doubts.last!.id
        let next = session.open.first { $0.id > last } ?? session.open.first
        session.selected = resolution == .acceptAll ? nil : next?.id
        session.draft = next?.main ?? ""
        refreshDerived()
        registerUnsettle(page: session.page.id, doubts: doubts.map(\.id), records: records,
                         name: resolution == .acceptAll ? "Accept All" : resolution == .unreadable ? "Can't Read" : "Accept")
    }

    private func registerUnsettle(page: PageID, doubts: [Int], records: [CorrectionRecord], name: String) {
        undoManager?.registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.unsettle(page: page, doubts: doubts, records: records, name: name) }
        }
        undoManager?.setActionName(name)
    }

    private func unsettle(page: PageID, doubts: [Int], records: [CorrectionRecord], name: String) {
        let ids = Set(records.map(\.id))
        corrections.removeAll { ids.contains($0.id) }
        write { store in try await store.changeCorrections(deleting: Array(ids), saving: [], edit: nil) }
        if let session, session.page.id == page {
            for id in doubts { session.settled[id] = nil }
            session.selected = doubts.first
            session.draft = session.selectedDoubt?.main ?? ""
        }
        refreshDerived()
        // Redo puts the same records back.
        undoManager?.registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.resettle(page: page, doubts: doubts, records: records, name: name) }
        }
        undoManager?.setActionName(name)
    }

    private func resettle(page: PageID, doubts: [Int], records: [CorrectionRecord], name: String) {
        corrections += records
        write { store in try await store.changeCorrections(deleting: [], saving: records, edit: nil) }
        if let session, session.page.id == page {
            for (id, r) in zip(doubts, records) { session.settled[id] = .init(final: r.final, correctionID: r.id) }
            session.selected = nil
        }
        refreshDerived()
        registerUnsettle(page: page, doubts: doubts, records: records, name: name)
    }

    /// ⌘↩: saves an open comment, otherwise finishes the page and opens the next, like Mail.
    func done() {
        guard let session else { return }
        if session.commentingLine != nil { saveComment(); return }
        guard session.open.isEmpty else { return }
        // A word box still open: its typed word goes in first.
        if session.word != nil { commitWord(LineMerge.typed(session.draft)) }
        if let line = session.focusedLine { commitLineEdit(line) }
        let transcript = session.transcript(profile: profile)
        var page = session.page
        discardSplitUndo(for: page.id)
        let wasReviewed = page.status == .reviewed
        page.status = .reviewed
        page.transcript = transcript
        let fixes = wasReviewed ? [] : session.fixes.map {
            CorrectionRecord(pageID: page.id, line: $0.line, tokens: $0.tokens, mainReading: $0.original, final: $0.term, resolution: .glossaryFix)
        }
        corrections += fixes
        setPage(page)
        let updated = page
        write { store in
            try await store.save(updated)
            for f in fixes { try await store.save(f) }
        }
        rebuildDays()
        // The page's corrections now live in its transcript, so undoing one would no longer change the page.
        undoManager?.removeAllActions(withTarget: self)
        undoManager?.removeAllActions(withTarget: pageOrderUndoTarget)
        if editingPageID == page.id { editingPageID = nil }
        let next = reviewPages.first { $0.order > page.order } ?? reviewPages.first
        let note = "Page \(pageNumber(page)) done."
        doneNote = (note, next.map { "Opening page \(pageNumber($0))." })
        self.session = nil
        selectedPageID = next?.id
        if let next { Task { await openPage(next.id) } }
        Task {
            try? await Task.sleep(for: .seconds(3))
            if self.doneNote?.done == note { self.doneNote = nil }
        }
    }

    /// A whole-line edit (double-click), saved at once and replayed when an unfinished page is opened again. It wins
    /// over the line's word fixes: each changed run of words against the line without them is a correction
    /// (`typedUnflagged`, with its box when `locateWord` found it), replacing the line's earlier ones and its fixes, so
    /// editing a line again records the net change.
    func commitLineEdit(_ line: Int) {
        guard let session, let after = session.edits[line], session.parsed.lines.indices.contains(line) else { return }
        discardSplitUndo(for: session.page.id)
        let page = session.page.id, words = session.words(line: line, withFixes: false), before = session.wordsText(line, withFixes: false)
        let fixIDs = Set((session.wordFixes[line] ?? [:]).values.map(\.id))
        let stale = corrections.filter { $0.pageID == page && $0.line == line && ($0.resolution == .typedUnflagged || fixIDs.contains($0.id)) }.map(\.id)
        let records = after == before ? [] : Learning.lineFixes(page: page, line: line, words: words,
                                                                           read: session.parsed.lines[line].tokens.map(\.text), after: after) {
            self.wordRects[page]?[Self.wordKey(line, $0)] ?? nil
        }
        if after == before { session.edits[line] = nil }
        session.wordFixes[line] = nil
        if session.edits[line] == nil { wholeLineEdits.remove("\(page)/\(line)") } else { wholeLineEdits.insert("\(page)/\(line)") }
        guard after != before || !stale.isEmpty else { return }
        corrections.removeAll { stale.contains($0.id) }
        corrections += records
        // Saved even when back to the original, so an earlier edit is not replayed.
        let edit = LineEdit(pageID: page, line: line, before: before, after: after)
        editedPages.insert(page)
        write { store in try await store.changeCorrections(deleting: stale, saving: records, edit: edit) }
        refreshDerived()
    }

    /// A word nobody flagged, fixed from its word box: `final` replaces the line's `tokens` (as `ReviewSession.pieces`
    /// groups them; an empty range inserts before token `tokens.lowerBound`). Token-level, so it sits beside the line's
    /// open and settled doubts (`LineMerge`); stored at once as its correction with `box`, replacing an earlier fix of
    /// the same tokens, and undoable. Back to what was there removes the fix. False on a line edited as a whole: its
    /// words no longer match the tokens, so edit the line instead.
    @discardableResult
    func fixWord(line: Int, tokens: Range<Int>, to final: String, box: NormalizedRect? = nil) -> Bool {
        guard let session, session.edits[line] == nil, session.parsed.lines.indices.contains(line) else { return false }
        if let box { wordRects[session.page.id, default: [:]][Self.wordKey(line, tokens)] = box }
        let old = session.wordFixes[line]?[tokens]
        let base = session.words(line: line, withFixes: false).filter { $0.tokens == tokens }.map(\.text).joined(separator: " ")
        let new = final == base ? nil : LineMerge.correction(page: session.page.id, line: line, tokens: tokens,
                                                             read: session.parsed.lines[line].tokens.map(\.text), final: final, box: box)
        guard old != nil || new != nil else { return true }
        setFix(page: session.page.id, line: line, tokens: tokens, to: new, replacing: old,
               name: LineMerge.hasUnreadable(final) ? "Can't Read" : tokens.isEmpty ? "Insert Word" : "Fix Word")
        return true
    }

    /// Puts `new` in place of `old` (either may be nil), in memory, the store and the open page; ⌘Z swaps them back.
    /// Nil tokens target the mark. An empty range targets a gap between words.
    private func setFix(page: PageID, line: Int, tokens: Range<Int>?, to new: CorrectionRecord?, replacing old: CorrectionRecord?, name: String) {
        // The line was edited as a whole since: the edit's own corrections stand for this fix; bringing it back would
        // count it twice. The undo step is dropped.
        guard tokens == nil || !wholeLineEdits.contains("\(page)/\(line)") else { return }
        corrections.removeAll { $0.id == old?.id }
        if let new { corrections.append(new) }
        write { store in try await store.changeCorrections(deleting: [old?.id].compactMap { $0 }, saving: [new].compactMap { $0 }, edit: nil) }
        if let session, session.page.id == page {
            if let tokens { session.wordFixes[line, default: [:]][tokens] = new }
            else { session.markFixes[line] = new }
        }
        refreshDerived()
        undoManager?.registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.setFix(page: page, line: line, tokens: tokens, to: old, replacing: new, name: name) }
        }
        undoManager?.setActionName(name)
    }

    static func wordKey(_ line: Int, _ tokens: Range<Int>) -> String { "\(line):\(tokens.lowerBound)-\(tokens.upperBound)" }

    /// Settings: words you fixed per page over the last 10 reviewed pages, and the 10 before (nil without them).
    var fixesPerPage: (now: Double, before: Double?)? {
        Learning.fixesPerPage(reviewed: pages.filter { $0.status == .reviewed }.map(\.id), corrections: corrections)
    }

    func startComment() {
        guard let session, session.commentingLine == nil else { return }
        let line = session.focusedLine ?? session.selectedDoubt?.line ?? session.word?.line ?? session.lastFocusedLine
        session.word = nil
        guard let line else { return }
        session.selected = nil
        session.commentingLine = line
        session.editingComment = nil
        session.commentDraft = ""
    }

    func editComment(_ comment: Comment) {
        guard let session, session.commentingLine == nil, case let .line(page, line) = comment.anchor,
              page == session.page.id else { return }
        session.word = nil
        session.selected = nil
        session.commentingLine = line
        session.editingComment = comment
        session.commentDraft = comment.text
    }

    func saveComment() {
        guard let session, let line = session.commentingLine else { return }
        let text = session.commentDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        let previous = session.editingComment
        guard !text.isEmpty else { return }
        session.commentingLine = nil
        session.editingComment = nil
        session.commentDraft = ""
        guard text != previous?.text else { return }
        var note = previous ?? Comment(anchor: .line(page: session.page.id, line: line), text: text)
        note.text = text
        setJournalNote(note, replacing: previous)
    }

    func setJournalNote(_ note: Comment?, replacing previous: Comment?, failureDraft: JournalNoteDraft? = nil) {
        guard let store = services?.store else { return }
        // The same note can be open in Review and Days, or changed by Undo while being edited.
        if let previous, !comments.contains(previous) {
            error = "This note changed or was deleted. Open it again to edit the latest version."
            return
        }
        if let previous { comments.removeAll { $0.id == previous.id } }
        if let note { comments.append(note) }
        refreshDerived()
        let isUndoOrRedo = undoManager.map { $0.isUndoing || $0.isRedoing } ?? false
        if isUndoOrRedo { registerNoteUndo(note, replacing: previous) }
        let pending = lastWrite
        lastWrite = Task {
            await pending?.value
            do {
                if let note { try await store.save(note) }
                else if let previous { try await store.deleteComment(id: previous.id) }
                if !isUndoOrRedo { registerNoteUndo(note, replacing: previous) }
            } catch {
                if let id = note?.id ?? previous?.id, comments.first(where: { $0.id == id }) == note {
                    comments.removeAll { $0.id == id }
                    if let previous { comments.append(previous) }
                    refreshDerived()
                }
                if journalNoteDraft == nil, let failureDraft, journalNoteAnchor == failureDraft.anchor {
                    journalNoteText = failureDraft.text
                    journalNoteDraft = failureDraft
                }
                self.error = Self.message(error)
            }
        }
    }

    private func registerNoteUndo(_ note: Comment?, replacing previous: Comment?) {
        undoManager?.registerUndo(withTarget: journalUndoTarget) { [weak self] _ in
            MainActor.assumeIsolated { self?.setJournalNote(previous, replacing: note) }
        }
        undoManager?.setActionName(note == nil ? "Delete Note" : previous == nil ? "Add Note" : "Edit Note")
    }

    func comments(page: PageID, line: Int) -> [Comment] {
        comments.filter { $0.anchor == .line(page: page, line: line) }.sorted { $0.createdAt < $1.createdAt }
    }

    /// A day's first page can change on reorder. Its notebook and date stay the same.
    func dayAnchor(for doc: JournalDocument) -> Comment.Anchor? {
        guard case let .day(date) = doc.kind, let first = doc.pageIDs.first.flatMap(page) else { return nil }
        return .day(date, notebookID: first.notebookID)
    }

    /// Day comments, and line comments whose line falls in this day.
    func comments(for doc: JournalDocument) -> [Comment] {
        let heading = dayAnchor(for: doc)
        return comments.filter { c in
            switch c.anchor {
            case .day: c.anchor == heading
            case .line: lineCommentDays[c.id] == doc.id
            }
        }.sorted { $0.createdAt < $1.createdAt }
    }

    /// The document holding a page's line: the latest entry or day start on that page at or above the line.
    func dayID(page: PageID, line: Int) -> String? {
        var best: (line: Int, id: String)?
        func consider(_ l: Int, _ id: String) { if l <= line, l >= (best?.line ?? -1) { best = (l, id) } }
        for doc in days {
            if let start = doc.start, start.page == page { consider(start.line, doc.id) }
            for e in doc.entries where e.pageID == page { if let l = e.line { consider(l, doc.id) } }
        }
        return best?.id ?? days.first { $0.pageIDs.contains(page) }?.id
    }

    private func rebuildDays() {
        days = JournalDocument.days(from: pages, profile: profile)
        write { store in
            let docs = try await JournalDocument.days(from: store.pages(), profile: store.profile())
            try await store.replaceDays(docs)
        }
        refreshDerived()
    }

    /// Days › Edit: reopen a reviewed page in Review.
    func edit(page id: PageID) {
        editingPageID = id
        section = .review
        selectedPageID = id
        Task { await openPage(id) }
    }

    func removePage(_ id: PageID) {
        removeFromLibrary(notebook: nil, ids: [id])
    }

    func deleteNotebook(_ notebook: Notebook, expectedPages: Set<PageID>) {
        removeFromLibrary(notebook: notebook, ids: expectedPages)
    }

    private func removeFromLibrary(notebook: Notebook?, ids: Set<PageID>) {
        guard let images = services?.images else { return }
        manageLibrary(pages: ids, removing: true) { [self] store in
            let result = try await store.removeFromLibrary(notebookID: notebook?.id, expectedPages: ids)
            notebooks = result.notebooks
            if let first = notebooks.first, currentNotebook == nil { setNotebook(first.id) }
            if let notebook {
                if section == .notebook(notebook) { section = .days }
                let removedBatches = Set(batches.filter { $0.notebookID == notebook.id }.map(\.id))
                queue.removeAll { removedBatches.contains($0.batchID) }
            }
            forgetPages(ids)
            dropEmptyBatches()
            refreshLibrarySelection()

            // The database has committed. A file error cannot bring back rows or hide the remaining failures.
            let failures = await Task.detached {
                result.unusedImages.count { name in
                    do { try images.delete(name); return false } catch { return true }
                }
            }.value
            if failures > 0 {
                let files = failures == 1 ? "one image file" : "\(failures) image files"
                error = "Deletion finished, but Nib couldn’t remove \(files) from the library."
            }
        }
    }

    private func forgetPages(_ ids: Set<PageID>) {
        guard !ids.isEmpty else { return }
        let wasOpen = selectedPageID.map(ids.contains) == true
        if wasOpen { closeSession() }
        else if let session, ids.contains(session.page.id) { self.session = nil }
        if editingPageID.map(ids.contains) == true { editingPageID = nil }
        if reasoningPageID.map(ids.contains) == true { reasoningPageID = nil }
        if splitPageID.map(ids.contains) == true { splitPageID = nil }
        pages.removeAll { ids.contains($0.id) }
        corrections.removeAll { ids.contains($0.pageID) }
        comments.removeAll { if case let .line(p, _) = $0.anchor { ids.contains(p) } else { false } }
        for id in ids {
            discardSplitUndo(for: id)
            outputs[id] = nil
            boxCache[id] = nil
            readTraces[id] = nil
            wordRects[id] = nil
            markRects[id] = nil
            marksTried[id] = nil
        }
        boxQueue.removeAll(where: ids.contains)
        cancelPrepare(ids)
        editedPages.subtract(ids)
        boxesTried.subtract(ids)
        boxesFailed.subtract(ids)
        queue.removeAll { ids.contains($0.id) }
        readingRun.subtract(ids)
        // Undoing a fix or note must never recreate a row referencing a deleted page.
        undoManager?.removeAllActions(withTarget: self)
        undoManager?.removeAllActions(withTarget: journalUndoTarget)
        if wasOpen { select(page: reviewPages.first?.id) }
    }

    /// Batches whose rows were all cleared, dismissed or removed.
    func dropEmptyBatches() {
        batches.removeAll { b in !queue.contains { $0.batchID == b.id } }
    }

    // MARK: Glossary

    /// Adds the suggestion's misreads to the entry for its term (new or existing) with these settings, and selects it.
    func addSuggestion(_ s: GlossarySuggestion, kind: GlossaryKind, mode: GlossaryMode, note: String?) {
        var entry = glossary.first { $0.term.lowercased() == s.term.lowercased() } ?? GlossaryEntry(term: s.term, kind: kind)
        entry.misreads += s.misreads
        entry.kind = kind
        entry.mode = mode
        entry.note = note
        save(entry)
        selectedGlossary = "entry:\(entry.id)"
    }

    /// Also dismisses the suggestion its corrections would now make, so the word does not come straight back.
    func deleteGlossary(_ entry: GlossaryEntry) {
        glossary.removeAll { $0.id == entry.id }
        write { store in try await store.deleteGlossaryEntry(id: entry.id) }
        refreshDerived()
        for s in suggestions where Glossary.key(s.term) == Glossary.key(entry.term) { dismiss(s) }
        selectedGlossary = nil
    }

    /// Hidden until its misreads change.
    func dismiss(_ s: GlossarySuggestion) {
        let d = DismissedSuggestion(s)
        dismissed.insert(d)
        write { store in try await store.dismiss(d) }
        refreshDerived()
        selectedGlossary = nil
    }

    func save(_ entry: GlossaryEntry) {
        if let i = glossary.firstIndex(where: { $0.id == entry.id }) { glossary[i] = entry } else { glossary.append(entry) }
        write { store in try await store.save(entry) }
        refreshDerived()
    }

    func openGlossary(_ id: UUID) {
        section = .glossary
        selectedGlossary = "entry:\(id)"
    }

    func openDay(_ id: String) {
        journalMode = .days
        journalPassage = nil
        section = .days
        selectedDayID = id
    }

    func moveJournalPage(_ source: PageID, relativeTo target: PageID, after: Bool) {
        if let move = PageMove.moving(source, relativeTo: target, after: after, in: pages) { apply(move) }
    }

    /// Moves at once in memory and queues the store write behind earlier writes, so a second move (or ⌘Z) made
    /// before the first is saved builds on it. A failed write reloads the order from the store.
    private func apply(_ move: PageMove) {
        guard let moved = try? move.applied(to: pages), let store = services?.store else { return }
        pages = moved
        days = JournalDocument.days(from: pages, profile: profile)
        refreshDerived()
        if showsDays, let selected = journalPageID, selectedJournalDay?.pageIDs.contains(selected) != true {
            selectedDayID = dayID(page: selected, line: 0) ?? selectedDayID
        }
        undoManager?.registerUndo(withTarget: pageOrderUndoTarget) { [weak self] _ in
            MainActor.assumeIsolated { self?.apply(move.inverse) }
        }
        undoManager?.setActionName("Move Page")
        let previous = lastWrite
        lastWrite = Task {
            await previous?.value
            do {
                try await store.reorderReviewedPages(notebookID: move.notebookID, expected: move.expected, ordered: move.ordered)
            } catch {
                self.error = Self.message(error)
                undoManager?.removeAllActions(withTarget: pageOrderUndoTarget)
                if let stored = try? await store.pages() {
                    pages = stored
                    days = JournalDocument.days(from: pages, profile: profile)
                    refreshDerived()
                }
            }
        }
    }

    // MARK: Profile

    /// Lines the main readers wrote with `¿`, for the Unknown mark row and its crops.
    var unknownMarks: [(page: PageRecord, line: Int)] { unknown.marks }

    /// Lines "Update N past lines" would relabel.
    var unknownMarkCount: Int { unknown.count }

    private var unknown: (marks: [(page: PageRecord, line: Int)], count: Int) {
        _ = (pages, outputs, profile) // read even on a cache hit, so views redraw when they change
        if let unknownCache { return unknownCache }
        let marks = pages.flatMap { page -> [(page: PageRecord, line: Int)] in
            ParsedPage(parsing: pageText(page), profile: profile).lines.enumerated()
                .filter { $0.element.signifier == JournalProfile.unknownSymbol }.map { (page, $0.offset) }
        }
        let result = (marks: marks, count: ParsedPage.countLines(using: JournalProfile.unknownSymbol, in: pages.map(pageText), profile: profile))
        unknownCache = result
        return result
    }

    /// A signifier example crop: the line's start mark, grounded by the model, with a little paper around it. A page
    /// with line anchors but no mark box has the mark grounded on its own (one crop call); a page to review still
    /// waiting for its boxes is queued for the normal locate, which fills it; a reviewed page without anchors (never in
    /// the box queue) has its lines boxed with the mark. Paused like the queue. nil when there is no mark box (yet), or
    /// boxes are Off: no mark box, no crop.
    // ponytail: stored line indices are the main reading's; a reviewed page whose lines were inserted may be off by one.
    func markRect(page id: PageID, line: Int) async -> NormalizedRect? {
        guard let services, let locator = services.locator(), let page = page(id) else { return nil }
        if let rect = markRects[id]?[line] { return rect }
        let stored = await storedBoxes(id)
        var mark = WordBox.matched([(line: line, text: "")], in: stored.words)[0]
        if mark == nil {
            guard !boxModelMissing, !boxRetryScheduled else { return nil }
            let noAnchors = stored.lines.isEmpty
            if noAnchors, page.status == .toReview {
                if !boxesTried.contains(id) { locateBoxes(id) }
                return nil
            }
            // One line call per page at a time; the other crops follow once its anchors are stored.
            guard marksTried[id]?.contains(line) != true, !(noAnchors && anchoring.contains(id)), let url = imageURL(page) else { return nil }
            marksTried[id, default: []].insert(line)
            if noAnchors { anchoring.insert(id) }
            defer { if noAnchors { anchoring.remove(id) } }
            let text = pageText(page), setting = boxModelSetting
            let flag = DoubtFlag(line: line, tokens: 0..<0, reason: .unknownSignifier)
            // Unstructured, so a crop view that reloads meanwhile does not cancel the call.
            let call = Task { try await locator.boxes(for: [flag], page: ParsedPage(parsing: text, profile: profile), image: url, lines: stored.lines) }
            let located: LocatedBoxes
            do {
                located = try await call.value
            } catch {
                guard boxModelSetting == setting else { marksTried[id]?.remove(line); return nil } // an old model's error
                switch error as? LocatorError {
                case .unavailable?: marksTried[id]?.remove(line); scheduleBoxRetry()
                case .notInstalled?: marksTried[id]?.remove(line); boxModelMissing = true
                default: break // failed: not asked again this launch
                }
                return nil
            }
            // Off, another model, or the page read again, rewritten or removed meanwhile: dropped.
            guard services.locator() != nil, boxModelSetting == setting, !removingPages.contains(id), let now = self.page(id), pageText(now) == text else {
                marksTried[id]?.remove(line)
                return nil
            }
            var boxes = boxCache[id] ?? stored
            let newLines = boxes.lines.isEmpty && !located.lines.isEmpty
            if newLines { boxes.lines = located.lines }
            if let rect = located.doubts.first ?? nil {
                boxes.words.append(WordBox(text: "", rect: rect, line: line))
                mark = rect
            }
            if boxes != boxCache[id] {
                boxCache[id] = boxes
                let saved = boxes
                write { store in
                    try await store.saveWordBoxes(saved.words, for: id)
                    if newLines { try await store.saveLineBoxes(saved.lines, for: id) }
                }
                if let session, session.page.id == id { session.attach(boxes) }
            }
        }
        guard let mark else { return nil }
        let rect = PhotoImport.markCrop(mark)
        markRects[id, default: [:]][line] = rect
        return rect
    }

    /// The Word boxes setting: a model name, or `none` (Off).
    var boxModelSetting: String { UserDefaults.standard.string(forKey: ReaderSettings.boxModel) ?? WordLocator.defaultModel }

    func newSignifierFromUnknown() {
        section = .settings
        settingsTab = .journal
        signifierSheet = SignifierDraft(symbol: "↳", name: "", meaning: .subItem, fromUnknown: true)
    }

    func saveSignifier(_ draft: SignifierDraft) throws(ProfileError) {
        var next = profile
        let signifier = Signifier(symbol: draft.symbol.trimmingCharacters(in: .whitespaces), name: draft.name.trimmingCharacters(in: .whitespaces),
                                  meaning: draft.meaning, exampleCropIDs: draft.original?.exampleCropIDs ?? [])
        if let original = draft.original, let i = next.signifiers.firstIndex(where: { $0.symbol == original.symbol }) {
            next.signifiers[i] = signifier
        } else {
            next.signifiers.append(signifier)
        }
        try next.validate()
        let marks = draft.fromUnknown ? Array(unknownMarks.prefix(3)) : []
        if draft.fromUnknown, draft.updatePast { relabel(from: JournalProfile.unknownSymbol, to: signifier.symbol, profile: next) }
        if let old = draft.original?.symbol, old != signifier.symbol { relabel(from: old, to: signifier.symbol, profile: next) }
        setProfile(next)
        if !marks.isEmpty { saveMarkCrops(marks, symbol: signifier.symbol) }
    }

    /// Cuts the unknown mark from up to three pages and keeps the crops as the signifier's examples.
    private func saveMarkCrops(_ marks: [(page: PageRecord, line: Int)], symbol: String) {
        guard let images = services?.images else { return }
        Task {
            var ids: [String] = []
            for m in marks {
                guard let rect = await markRect(page: m.page.id, line: m.line), let url = imageURL(m.page) else { continue }
                if let id = try? await Task.detached(operation: { try images.importCrop(pngData: try PhotoImport.cropPNG(url, rect: rect)) }).value {
                    ids.append(id)
                }
            }
            guard !ids.isEmpty, let i = profile.signifiers.firstIndex(where: { $0.symbol == symbol }) else { return }
            var next = profile
            next.signifiers[i].exampleCropIDs += ids
            profile = next
            let saved = next
            write { store in try await store.save(saved) }
        }
    }

    /// Deleting a signifier turns its lines into notes and drops it where it was a modifier; no words are lost.
    func deleteSignifier(_ symbol: String) {
        guard let signifier = profile.signifier(for: symbol) else { return }
        var next = profile
        next.signifiers.removeAll { $0.symbol == symbol }
        rewrite(using: symbol, profile: next) { ParsedPage.deleting(signifier, in: $0, profile: next) }
        setProfile(next)
    }

    func setDateFormat(_ format: DateFormat) {
        var next = profile
        next.dateFormat = format
        setProfile(next)
    }

    private func setProfile(_ next: JournalProfile) {
        profile = next
        write { store in try await store.save(next) }
        rebuildDays()
        if let id = selectedPageID { Task { await openPage(id) } }
    }

    /// Rewrites a line-start mark in stored transcripts and main readings that use it.
    private func relabel(from old: String, to new: String, profile next: JournalProfile) {
        rewrite(using: old, profile: next) { ParsedPage.relabel($0, from: old, to: new, profile: next) }
    }

    /// Applies `change` to every stored transcript and main reading that uses `symbol`.
    private func rewrite(using symbol: String, profile next: JournalProfile, _ change: (String) -> String) {
        func uses(_ text: String) -> Bool { ParsedPage.countLines(using: symbol, in: [text], profile: next) > 0 }
        for i in pages.indices {
            if let t = pages[i].transcript, uses(t) {
                pages[i].transcript = change(t)
                let page = pages[i]
                write { store in try await store.save(page) }
            }
            if var main = output(pages[i].id, .main), uses(main.text) {
                main.text = change(main.text)

                outputs[pages[i].id]?.removeAll { $0.role == .main }
                outputs[pages[i].id, default: []].append(main)
                let saved = main
                write { store in try await store.save(saved) }
            }
        }
    }
}

extension ImportItem.Status {
    var isOffline: Bool { if case .offline = self { true } else { false } }
    var isFailed: Bool { if case .failed = self { true } else { false } }
    var isImportFailed: Bool { if case .importFailed = self { true } else { false } }
}

/// The New/Edit Signifier sheet's form.
struct SignifierDraft: Identifiable {
    let id = UUID()
    var symbol: String
    var name: String
    var meaning: SignifierMeaning
    var original: Signifier?
    var fromUnknown = false
    var updatePast = true
}
