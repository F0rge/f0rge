import AppKit
import Foundation
import JournalCore
import UniformTypeIdentifiers

enum Section: Hashable {
    case review, days, tasks, glossary, importer, settings
    case notebook(String)

    var title: String {
        switch self {
        case .review: "To review"
        case .days: "Days"
        case .tasks: "Tasks"
        case .glossary: "Glossary"
        case .importer: "Import"
        case .settings: "Settings"
        case let .notebook(name): name
        }
    }

    /// Sections with a list column between the sidebar and the detail.
    var hasList: Bool {
        switch self {
        case .review, .days, .glossary, .notebook: true
        case .tasks, .importer, .settings: false
        }
    }
}

enum SettingsTab: String, CaseIterable { case readers = "Readers", journal = "Journal", storage = "Storage" }

/// One photo moving through Import.
struct ImportItem: Identifiable {
    enum Status: Equatable { case waiting, reading, ready, failed(String), offline(String) }
    let id = UUID()
    var name: String
    var file: URL
    var pageID: PageID?
    var status: Status
}

/// The app's state and actions, shared by the window, the menus and Settings.
@Observable @MainActor
final class AppModel {
    enum Load { case loading, failed(String), ready }

    private let makeServices: @Sendable () async throws -> AppServices
    private(set) var services: AppServices?
    private(set) var load: Load = .loading
    weak var undoManager: UndoManager?

    var section: Section = .review
    var sidebarShown = true
    var listShown = true
    var inspectorShown = true

    private(set) var pages: [PageRecord] = []
    private(set) var outputs: [PageID: [ReaderOutput]] = [:]
    private(set) var profile: JournalProfile = .default
    private(set) var glossary: [GlossaryEntry] = []
    private(set) var corrections: [CorrectionRecord] = []
    private(set) var comments: [Comment] = []
    private(set) var days: [JournalDocument] = []
    private(set) var tasks: [TrackedTask] = []
    private(set) var suggestions: [GlossarySuggestion] = []
    // ponytail: dismissed suggestions live in memory; PageStore has no place for them yet.
    private var dismissed: Set<String> = []
    var accounts: [ReaderAccount] = []
    var queue: [ImportItem] = []
    var showImporter = false
    var error: String?

    // Review
    var selectedPageID: PageID?
    /// A reviewed page reopened with Edit, listed alongside the pages to review.
    var editingPageID: PageID?
    private(set) var session: ReviewSession?
    private(set) var sessionError: String?
    var doneNote: (done: String, next: String?)?
    private var boxCache: [PageID: [WordBox]] = [:]

    // Days and Glossary
    var selectedDayID: String?
    var selectedGlossary: String?
    var glossaryFilter: GlossaryKind?

    // Settings
    var settingsTab: SettingsTab = .readers
    var signifierSheet: SignifierDraft?

    init(makeServices: @escaping @Sendable () async throws -> AppServices) {
        self.makeServices = makeServices
    }

    // MARK: Loading

    func start() async {
        guard services == nil else { return }
        await reload()
    }

    func reload() async {
        load = .loading
        do {
            let s: AppServices
            if let existing = services { s = existing } else { s = try await makeServices() }
            services = s
            accounts = s.accounts
            pages = try await s.store.pages()
            profile = try await s.store.profile()
            glossary = try await s.store.glossary()
            corrections = try await s.store.corrections()
            comments = try await s.store.comments()
            days = try await s.store.days()
            for page in pages where page.status != .reviewed {
                outputs[page.id] = try await s.store.readerOutputs(for: page.id)
            }
            refreshDerived()
            load = .ready
            if selectedPageID == nil { selectedPageID = reviewPages.first?.id }
            if selectedDayID == nil { selectedDayID = dayList.first?.id }
            if let id = selectedPageID { await openPage(id) }
            if !s.demoImports.isEmpty, queue.isEmpty { importFiles(s.demoImports) }
        } catch {
            load = .failed(error.localizedDescription)
        }
    }

    private func refreshDerived() {
        tasks = TrackedTask.derive(from: days, profile: profile)
        suggestions = Glossary(glossary).suggestions(from: corrections).filter { !dismissed.contains($0.term.lowercased()) }
    }

    /// Runs a store write; failures surface as an alert instead of being lost.
    private func write(_ work: @escaping @Sendable (any PageStore) async throws -> Void) {
        guard let store = services?.store else { return }
        Task {
            do { try await work(store) } catch { self.error = error.localizedDescription }
        }
    }

    func imageURL(_ page: PageRecord) -> URL? { services?.library.appendingPathComponent(page.imageFile) }
    func page(_ id: PageID) -> PageRecord? { pages.first { $0.id == id } }

    // MARK: Lists and counts

    var reviewPages: [PageRecord] {
        pages.filter { $0.status == .toReview || $0.id == editingPageID }
    }

    var openTaskCount: Int { tasks.filter { $0.state == .open || $0.state == .scheduled }.count }

    /// Open doubts per page for the list badges; the open page counts live.
    func openCount(_ page: PageRecord) -> Int {
        if let session, session.page.id == page.id { return session.open.count }
        guard let main = output(page.id, .main) else { return 0 }
        return makeReview(page: page, main: main, second: output(page.id, .second)).doubts.count
    }

    func output(_ page: PageID, _ role: ReaderRole) -> ReaderOutput? { outputs[page]?.first { $0.role == role } }

    func snippet(_ page: PageRecord) -> String {
        let text = page.transcript ?? output(page.id, .main)?.text ?? ""
        return ParsedPage(parsing: text, profile: profile).lines.first { $0.kind != .heading }?.text ?? ""
    }

    var dayList: [JournalDocument] { days.reversed() }

    // MARK: Review

    func select(page id: PageID?) {
        guard let id, id != session?.page.id else { return }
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

    private func openPage(_ id: PageID) async {
        guard let services, let page = page(id) else { session = nil; return }
        sessionError = nil
        if session?.page.id != id { session = nil }
        let main = page.status == .reviewed
            ? ReaderOutput(pageID: id, role: .main, readerName: "", text: page.transcript ?? "")
            : output(id, .main)
        guard let main else {
            sessionError = "This page has not been read yet."
            return
        }
        var review = makeReview(page: page, main: main, second: page.status == .reviewed ? nil : output(id, .second))
        if boxCache[id] == nil, let url = imageURL(page) {
            boxCache[id] = (try? await services.detector.detect(image: url)) ?? []
        }
        guard selectedPageID == id else { return }
        review.attachBoxes(boxCache[id] ?? [])
        let session = ReviewSession(page: page, review: review, imageURL: imageURL(page))
        // Corrections already saved for this page (an earlier sitting) stay settled.
        for c in corrections where c.pageID == id && c.resolution != .glossaryFix {
            if let d = session.doubts.first(where: { $0.line == c.line && $0.tokens == c.tokens }) {
                session.settled[d.id] = .init(final: c.final, correctionID: c.id)
            }
        }
        session.selected = nil
        self.session = session
    }

    private func makeReview(page: PageRecord, main: ReaderOutput, second: ReaderOutput?) -> ReviewBuild {
        let mainPage = ParsedPage(parsing: main.text, profile: profile)
        if page.status == .reviewed {
            return ReviewBuild(parsed: mainPage, fixes: [], flags: [], secondName: nil)
        }
        let previous = pages.last { $0.order < page.order }
        let previousHeading = previous.flatMap { p in
            (p.transcript ?? output(p.id, .main)?.text).map { ParsedPage(parsing: $0, profile: profile).lastHeading } ?? nil
        }
        let result = Doubt.review(main: mainPage, second: second.map { ParsedPage(parsing: $0.text, profile: profile) },
                                  glossary: Glossary(glossary), previousHeading: previousHeading)
        return ReviewBuild(parsed: result.page, fixes: result.fixes, flags: result.flags, secondName: second?.readerName)
    }

    func pick(_ doubt: ReviewDoubt) {
        guard let session else { return }
        session.selected = session.selected == doubt.id ? nil : doubt.id
        session.draft = session.settled[doubt.id]?.final ?? doubt.main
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
    }

    /// ↩: the typed word (main reading unless edited).
    func acceptDraft() {
        guard let session, let d = session.selectedDoubt else { return }
        let final = session.draft.trimmingCharacters(in: .whitespaces)
        let resolution: Resolution = final == d.main ? .acceptedMain : final == d.second ? .choseSecond : .typed
        settle([d], finals: [final], resolution: resolution)
    }

    /// ⌥↩: the other reading.
    func acceptSecond() {
        guard let session, let d = session.selectedDoubt, let second = d.second else { return }
        if d.reason == .unknownSignifier {
            newSignifierFromUnknown()
            return
        }
        settle([d], finals: [second], resolution: .choseSecond)
    }

    func acceptAll() {
        guard let session, !session.open.isEmpty else { return }
        let open = session.open
        settle(open, finals: open.map(\.main), resolution: .acceptAll)
    }

    private func settle(_ doubts: [ReviewDoubt], finals: [String], resolution: Resolution) {
        guard let session else { return }
        var records: [CorrectionRecord] = []
        for (d, final) in zip(doubts, finals) {
            let record = CorrectionRecord(pageID: session.page.id, line: d.line, tokens: d.tokens, mainReading: d.main, secondReading: d.second,
                                          final: final, resolution: resolution, wordBox: d.box)
            session.settled[d.id] = .init(final: final, correctionID: record.id)
            records.append(record)
        }
        corrections += records
        let saved = records
        write { store in for r in saved { try await store.save(r) } }
        let last = doubts.last!.id
        let next = session.open.first { $0.id > last } ?? session.open.first
        session.selected = resolution == .acceptAll ? nil : next?.id
        session.draft = next?.main ?? ""
        refreshDerived()
        let ids = doubts.map(\.id), recordIDs = records.map(\.id), pageID = session.page.id
        undoManager?.registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.unsettle(page: pageID, doubts: ids, records: recordIDs) }
        }
        undoManager?.setActionName(resolution == .acceptAll ? "Accept All" : "Accept")
    }

    private func unsettle(page: PageID, doubts: [Int], records: [UUID]) {
        corrections.removeAll { records.contains($0.id) }
        write { store in for id in records { try await store.deleteCorrection(id: id) } }
        if let session, session.page.id == page {
            for id in doubts { session.settled[id] = nil }
            session.selected = doubts.first
            session.draft = session.selectedDoubt?.main ?? ""
        }
        refreshDerived()
    }

    /// ⌘↩: saves an open comment, otherwise finishes the page and opens the next, like Mail.
    func done() {
        guard let session else { return }
        if session.commentingLine != nil { saveComment(); return }
        acceptAll()
        let transcript = session.transcript(profile: profile)
        var page = session.page
        let wasReviewed = page.status == .reviewed
        page.status = .reviewed
        page.transcript = transcript
        let fixes = wasReviewed ? [] : session.fixes.map {
            CorrectionRecord(pageID: page.id, line: $0.line, tokens: $0.tokens, mainReading: $0.original, final: $0.term, resolution: .glossaryFix)
        }
        corrections += fixes
        if let i = pages.firstIndex(where: { $0.id == page.id }) { pages[i] = page }
        let updated = page
        write { store in
            try await store.save(updated)
            for f in fixes { try await store.save(f) }
        }
        rebuildDays()
        if editingPageID == page.id { editingPageID = nil }
        let next = reviewPages.first { $0.order > page.order } ?? reviewPages.first
        doneNote = ("Page \(page.order) done.", next.map { "Opening page \($0.order)." })
        self.session = nil
        selectedPageID = next?.id
        if let next { Task { await openPage(next.id) } }
        Task {
            try? await Task.sleep(for: .seconds(3))
            if self.doneNote?.done == "Page \(page.order) done." { self.doneNote = nil }
        }
    }

    func commitLineEdit(_ line: Int) {
        guard let session, let after = session.edits[line] else { return }
        let before = session.wordsText(line)
        guard after != before else { session.edits[line] = nil; return }
        let edit = LineEdit(pageID: session.page.id, line: line, before: before, after: after)
        write { store in try await store.save(edit) }
    }

    func startComment() {
        guard let session else { return }
        let line = session.focusedLine ?? session.selectedDoubt?.line ?? session.lastFocusedLine
        guard let line else { return }
        session.selected = nil
        session.commentingLine = line
        session.commentDraft = ""
    }

    func saveComment() {
        guard let session, let line = session.commentingLine else { return }
        let text = session.commentDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        session.commentingLine = nil
        session.commentDraft = ""
        guard !text.isEmpty else { return }
        addComment(Comment(anchor: .line(page: session.page.id, line: line), text: text))
    }

    func addComment(_ comment: Comment) {
        comments.append(comment)
        write { store in try await store.save(comment) }
    }

    func comments(page: PageID, line: Int) -> [Comment] {
        comments.filter { $0.anchor == .line(page: page, line: line) }.sorted { $0.createdAt < $1.createdAt }
    }

    private func rebuildDays() {
        let reviewed = pages.filter { $0.status == .reviewed }.map {
            ReviewedPage(id: $0.id, type: $0.type, page: ParsedPage(parsing: $0.transcript ?? "", profile: profile))
        }
        days = JournalDocument.assemble(reviewed)
        let docs = days
        write { store in try await store.replaceDays(docs) }
        refreshDerived()
    }

    /// Days › Edit: reopen a reviewed page in Review.
    func edit(page id: PageID) {
        editingPageID = id
        section = .review
        selectedPageID = id
        Task { await openPage(id) }
    }

    // MARK: Glossary

    func addSuggestion(_ s: GlossarySuggestion, kind: GlossaryKind) {
        if var entry = glossary.first(where: { $0.term.lowercased() == s.term.lowercased() }) {
            entry.misreads += s.misreads
            save(entry)
        } else {
            let entry = GlossaryEntry(term: s.term, kind: kind, misreads: s.misreads)
            save(entry)
            selectedGlossary = "entry:\(entry.id)"
        }
    }

    func dismiss(_ s: GlossarySuggestion) {
        dismissed.insert(s.term.lowercased())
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
        glossaryFilter = nil
        selectedGlossary = "entry:\(id)"
    }

    func openDay(_ id: String) {
        section = .days
        selectedDayID = id
    }

    // MARK: Import

    func importFiles(_ urls: [URL]) {
        let images = urls.flatMap { url -> [URL] in
            if (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true {
                let files = (try? FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)) ?? []
                return files.filter(Self.isImage).sorted { $0.lastPathComponent < $1.lastPathComponent }
            }
            return Self.isImage(url) ? [url] : []
        }
        for url in images {
            let item = ImportItem(name: url.deletingPathExtension().lastPathComponent, file: url, status: .reading)
            queue.insert(item, at: 0)
            Task { await process(item.id) }
        }
    }

    /// Continuity Camera and drag and drop hand over image data.
    func importImageData(_ data: Data, type: UTType) {
        guard let services else { return }
        let url = services.library.appendingPathComponent("incoming-\(UUID().uuidString).\(type.preferredFilenameExtension ?? "jpg")")
        do {
            try data.write(to: url)
            importFiles([url])
        } catch {
            self.error = error.localizedDescription
        }
    }

    private static func isImage(_ url: URL) -> Bool {
        UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true
    }

    func retry(_ id: ImportItem.ID) {
        guard let i = queue.firstIndex(where: { $0.id == id }) else { return }
        queue[i].status = .reading
        Task { await process(id) }
    }

    func retryOffline() {
        for item in queue where item.status.isOffline { retry(item.id) }
    }

    /// Copies the photo into the library, then has both readers read it.
    // ponytail: one photo is one page; splitting spreads and straightening are not built yet.
    private func process(_ id: ImportItem.ID) async {
        guard let services, var item = queue.first(where: { $0.id == id }) else { return }
        func update(_ status: ImportItem.Status) {
            item.status = status
            if let i = queue.firstIndex(where: { $0.id == id }) { queue[i] = item }
        }
        do {
            var page: PageRecord
            if let pid = item.pageID, let existing = self.page(pid) {
                page = existing
            } else {
                let file = "pages/\(UUID().uuidString)-\(item.file.lastPathComponent)"
                let destination = services.library.appendingPathComponent(file)
                if item.file.deletingLastPathComponent() == services.library {
                    try FileManager.default.moveItem(at: item.file, to: destination)
                } else {
                    try FileManager.default.copyItem(at: item.file, to: destination)
                }
                page = PageRecord(order: (pages.map(\.order).max() ?? 0) + 1, imageFile: file)
                pages.append(page)
                item.pageID = page.id
                item.file = destination
                update(.reading)
                let saved = page
                try await services.store.save(saved)
            }
            guard UserDefaults.standard.object(forKey: "readOnImport") as? Bool ?? true else { update(.waiting); return }

            let prompt = readerPrompt()
            let image = services.library.appendingPathComponent(page.imageFile)
            for (role, reader) in [(ReaderRole.main, services.mainReader), (.second, services.secondReader)] where output(page.id, role) == nil {
                do {
                    let text = try await reader.read(image: image, prompt: prompt, attachments: [])
                    let out = ReaderOutput(pageID: page.id, role: role, readerName: reader.name, text: text)
                    outputs[page.id, default: []].append(out)
                    try await services.store.save(out)
                } catch ReaderError.unavailable {
                    setAccount(reader.name, .offline)
                    update(.offline(reader.name))
                    return
                }
            }
            setAccount(services.secondReader.name, nil)
            page.status = .toReview
            if let i = pages.firstIndex(where: { $0.id == page.id }) { pages[i] = page }
            let ready = page
            try await services.store.save(ready)
            update(.ready)
            if selectedPageID == nil { select(page: page.id) }
        } catch {
            update(.failed(error.localizedDescription))
        }
    }

    private func setAccount(_ name: String, _ status: ReaderAccount.Status?) {
        guard let i = accounts.firstIndex(where: { $0.name.hasPrefix(name) || name.hasPrefix($0.name) }) else { return }
        if let status { accounts[i].status = status } else if accounts[i].status == .offline { accounts[i].status = services?.accounts[i].status ?? .running }
    }

    private func readerPrompt() -> String {
        let count = UserDefaults.standard.object(forKey: "examplePages") as? Int ?? 3
        let useGlossary = UserDefaults.standard.object(forKey: "useGlossary") as? Bool ?? true
        let examples = pages.filter { $0.status == .reviewed }.suffix(count).map { ParsedPage(parsing: $0.transcript ?? "", profile: profile) }
        return ReaderPrompt.build(profile: profile, glossary: useGlossary ? glossary : [], examples: Array(examples))
    }

    // MARK: Profile

    /// Lines the main readers wrote with `¿`, for the Unknown mark row.
    var unknownMarks: [(page: PageRecord, line: Int)] {
        pages.flatMap { page -> [(page: PageRecord, line: Int)] in
            let text = page.transcript ?? output(page.id, .main)?.text ?? ""
            return ParsedPage(parsing: text, profile: profile).lines.enumerated()
                .filter { $0.element.signifier == JournalProfile.unknownSymbol }.map { (page, $0.offset) }
        }
    }

    func box(page: PageID, line: Int) -> NormalizedRect? {
        boxCache[page]?.first { $0.line == line }?.rect
    }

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
        let oldSymbol = draft.original?.symbol
        setProfile(next)
        if draft.fromUnknown, draft.updatePast { relabel(from: JournalProfile.unknownSymbol, to: signifier.symbol) }
        if let oldSymbol, oldSymbol != signifier.symbol { relabel(from: oldSymbol, to: signifier.symbol) }
    }

    /// Deleting a signifier turns its lines into notes; nothing is dropped.
    func deleteSignifier(_ symbol: String) {
        var next = profile
        next.signifiers.removeAll { $0.symbol == symbol }
        let note = next.signifiers.first { $0.meaning == .note }?.symbol ?? "-"
        relabel(from: symbol, to: note)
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

    /// Rewrites the line-start mark in transcripts and main readings.
    private func relabel(from old: String, to new: String) {
        func swap(_ text: String) -> String {
            text.components(separatedBy: "\n").map { line in
                line.hasPrefix(old + " ") ? new + line.dropFirst(old.count) : line
            }.joined(separator: "\n")
        }
        for i in pages.indices {
            if let t = pages[i].transcript {
                pages[i].transcript = swap(t)
                let page = pages[i]
                write { store in try await store.save(page) }
            }
            if let main = output(pages[i].id, .main), let j = outputs[pages[i].id]?.firstIndex(of: main) {
                var out = main
                out.text = swap(main.text)
                outputs[pages[i].id]?[j] = out
                let saved = out
                write { store in try await store.save(saved) }
            }
        }
    }
}

extension ImportItem.Status {
    var isOffline: Bool { if case .offline = self { true } else { false } }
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
