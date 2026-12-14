import Foundation
import NibCore
import OSLog
import UniformTypeIdentifiers

/// Pipeline stages only: never reader text or reader error messages, which can quote the journal.
let log = Logger(subsystem: "com.f0rge.nib", category: "pipeline")

/// Import (photo → pages), reading (two readers per page, doubts, word boxes) and reader accounts.
extension AppModel {
    var readOnImport: Bool { UserDefaults.standard.object(forKey: "readOnImport") as? Bool ?? true }
    var keepOriginals: Bool { UserDefaults.standard.object(forKey: "keepOriginals") as? Bool ?? true }

    // MARK: Import

    /// Folders, photos and drops as one batch into `notebook`, else Import's notebook, captured now. Items go in by
    /// file name, a folder's photos in its place. `temporary` files are deleted once copied into the library. One loop
    /// cuts the photos of every batch one at a time, in the order they came. The first photo may replace a held page
    /// (`replacing`, a retake); every import drops a retake still pending.
    func importFiles(_ urls: [URL], temporary: Bool = false, into notebook: UUID? = nil, replacing held: PageID? = nil) {
        retakePageID = nil
        func byName(_ a: URL, _ b: URL) -> Bool { a.lastPathComponent.localizedStandardCompare(b.lastPathComponent) == .orderedAscending }
        let photos = urls.sorted(by: byName).flatMap { url -> [URL] in
            if (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true {
                let files = (try? FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)) ?? []
                return files.filter(Self.isImage).sorted(by: byName)
            }
            return Self.isImage(url) ? [url] : []
        }
        log.info("Importing \(photos.count) photo(s)")
        guard !photos.isEmpty else { return }
        let batch = ImportBatch(notebookID: notebook ?? currentNotebookID, started: Date(), photos: photos.count)
        batches.append(batch)
        if let held { retakeArriving = held }
        for (i, url) in photos.enumerated() {
            let item = ImportItem(id: UUID(), status: .preparing, batchID: batch.id, file: url.lastPathComponent)
            queue.append(item)
            pendingPhotos.append((item.id, url, temporary, i == 0 ? held : nil))
        }
        guard cuttingID == nil else { return }
        cuttingID = pendingPhotos.first?.item
        Task {
            while !pendingPhotos.isEmpty {
                let next = pendingPhotos.removeFirst()
                cuttingID = next.item
                await importPhoto(next.item, next.url, replacing: next.replacing)
                if next.temporary { try? FileManager.default.removeItem(at: next.url) }
            }
            cuttingID = nil
        }
    }

    /// Continuity Camera: the photos delivered together are one batch into Import's notebook, and Import opens. After
    /// Retake with iPhone, the first of them replaces the held page (`importPhoto`).
    @discardableResult
    func importProviders(_ providers: [NSItemProvider]) -> Task<Void, Never> {
        section = .importer
        return Task {
            var photos: [(Data, UTType)] = []
            for provider in providers {
                let type = provider.registeredContentTypes.first { $0.conforms(to: .image) } ?? .jpeg
                // @Sendable: the provider calls back off the main thread, so the closure must not be main-actor isolated.
                let data = await withCheckedContinuation { (done: CheckedContinuation<Data?, Never>) in
                    _ = provider.loadDataRepresentation(for: type) { @Sendable data, _ in done.resume(returning: data) }
                }
                if let data { photos.append((data, type)) }
            }
            importImageData(photos, replacing: photos.isEmpty ? nil : pendingRetake)
        }
    }

    /// Image data (Continuity Camera) written to temporary files, then imported as one batch.
    func importImageData(_ photos: [(data: Data, type: UTType)], replacing held: PageID? = nil) {
        guard !photos.isEmpty else { return }
        let folder = FileManager.default.temporaryDirectory.appending(path: "NibIncoming/\(UUID().uuidString)", directoryHint: .isDirectory)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let urls = try photos.enumerated().map { i, photo in
                let url = folder.appending(path: "iPhone photo \(i + 1).\(photo.type.preferredFilenameExtension ?? "jpg")")
                try photo.data.write(to: url)
                return url
            }
            importFiles(urls, temporary: true, replacing: held)
        } catch {
            self.error = Self.message(error)
        }
    }

    private static func isImage(_ url: URL) -> Bool {
        UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true
    }

    /// Copies, straightens and splits one photo into pages of its batch's notebook; its row becomes their rows, on
    /// their way through Prepare. A photo that fails keeps its row with the reason. A retake (`held`) cut into one page
    /// replaces the held page in place instead (`replaceHeld`); a spread is imported as new pages and the held page stays.
    private func importPhoto(_ item: UUID, _ url: URL, replacing held: PageID? = nil) async {
        defer { if let held, retakeArriving == held { retakeArriving = nil } }
        if managingLibrary { await flushWrites() }
        guard let row = queue.first(where: { $0.id == item }) else { return }
        guard let services else { return setItem(item, .importFailed("The library isn't open.")) }
        let notebook = batches.first { $0.id == row.batchID }?.notebookID ?? currentNotebookID
        let images = services.images, keep = keepOriginals
        do {
            let result = try await Task.detached { try PhotoImport.run(url, library: images, keepOriginal: keep) }.value
            while managingLibrary { await flushWrites() }
            if let held, let page = page(held), queue.first(where: { $0.id == held })?.status == .held, !recutting.contains(held) {
                if result.pages.count == 1 { return try await replaceHeld(page, with: result, row: item) }
                retakeNote = "The retake was a two-page spread, so it was added as new pages. Page \(pageNumber(page)) is still held."
            }
            var order = pages.map(\.order).max() ?? 0
            let new = result.pages.enumerated().map { i, file in
                order += 1
                return PageRecord(notebookID: notebook, order: order, imageFile: file, sourceImage: result.original,
                                  quarterTurns: result.quarterTurns, splitFraction: result.split, side: result.split == nil ? nil : i)
            }
            pages += new
            do {
                for page in new { try await services.store.save(page) }
            } catch {
                // Nothing half-imported stays behind.
                let ids = new.map(\.id)
                pages.removeAll { ids.contains($0.id) }
                for page in new {
                    try? await services.store.deletePage(id: page.id)
                    try? images.delete(page.imageFile)
                }
                if let original = result.original { try? images.delete(original) }
                throw error
            }
            log.info("Imported a photo as \(new.count) page(s), split: \(result.split.map { String(format: "%.3f", $0) } ?? "none", privacy: .public)")
            let rows = new.map { ImportItem(id: $0.id, status: .preparing, batchID: row.batchID, file: row.file) }
            if let i = queue.firstIndex(where: { $0.id == item }) { queue.replaceSubrange(i...i, with: rows) } else { queue += rows }
            prepare(new, read: readOnImport)
        } catch {
            log.error("Import failed: \(Self.message(error), privacy: .private)")
            setItem(item, .importFailed(Self.message(error)))
        }
    }

    /// A retake cut into one page: the held page keeps its id, place, notebook and notes, takes the new crop and photo,
    /// and goes through Prepare again. Its old files go once it is saved, unless a page still uses them.
    private func replaceHeld(_ held: PageRecord, with result: PhotoImport.Result, row: UUID) async throws {
        guard let services else { return }
        var page = held
        page.imageFile = result.pages[0]
        page.sourceImage = result.original
        page.quarterTurns = result.quarterTurns
        page.splitFraction = nil
        page.side = nil
        page.prep = nil
        do {
            try await saveNewImage(page, newPhoto: true)
        } catch {
            for file in [result.pages[0], result.original].compactMap({ $0 }) { try? services.images.delete(file) }
            throw error
        }
        discardSplitUndo(for: page.id)
        queue.removeAll { $0.id == row }
        dropEmptyBatches()
        for file in [held.imageFile, held.sourceImage, held.prep?.file].compactMap({ $0 }) where !fileInUse(file) {
            try? services.images.delete(file)
        }
        log.info("Page \(page.order): replaced by its retake")
        prepare([page], read: readOnImport)
    }

    /// An unread page whose image changed (a retake, or a new prep): saved with nothing read from the old image, in one
    /// store transaction. Outputs one reader already gave, boxes and any answers go, in the store and in memory, so the
    /// readers all read the new image.
    func saveNewImage(_ page: PageRecord, newPhoto: Bool = false) async throws {
        guard let store = services?.store else { return }
        var reading = PageReading(page: page)
        reading.newPhoto = newPhoto
        try await store.replaceReadings([reading])
        applyReading(reading)
    }

    /// A library file a page uses, as its crop, its photo or its prepared copy; `except` those pages.
    func fileInUse(_ file: String, except ids: Set<PageID> = []) -> Bool {
        pages.contains { !ids.contains($0.id) && ($0.imageFile == file || $0.sourceImage == file || $0.prep?.file == file) }
    }

    /// Both pages cut from the same photo as `page`, left first; empty unless it is a split spread.
    func spread(of page: PageRecord) -> [PageRecord] {
        guard let source = page.sourceImage, page.splitFraction != nil else { return [] }
        return pages.filter { $0.sourceImage == source }.sorted { ($0.side ?? 0) < ($1.side ?? 0) }
    }

    /// Recuts replace both halves. Never reset a page in a different notebook as a side effect.
    func canAdjustSplit(_ id: PageID) -> Bool {
        guard let page = page(id) else { return false }
        let spread = spread(of: page)
        return spread.count == 2 && !spread.contains { p in
            p.notebookID != page.notebookID || p.status == .reviewed || recutting.contains(p.id)
                || queue.contains { $0.id == p.id && ($0.status == .reading || $0.status == .preparing) }
        }
    }

    func canAdjustSplit(_ id: PageID, to split: Double) -> Bool {
        guard (0.1...0.9).contains(split), let previous = page(id)?.splitFraction else { return false }
        return split != previous && canAdjustSplit(id)
    }

    /// The sheet confirms the change. A second check here covers stale sheets and unchanged positions.
    @discardableResult
    func adjustSplit(_ id: PageID, to split: Double) -> Task<Void, Never>? {
        guard canAdjustSplit(id, to: split), let page = page(id) else { return nil }
        return replaceReadings(spread(of: page), split: split)
    }

    func discardSplitUndo(for id: PageID) {
        guard lastSplit.contains(where: { $0.page.id == id }) else { return }
        lastSplit = []
        undoManager?.removeAllActions(withTarget: splitUndoTarget)
    }

    /// Not while either page is cut again or prepared: its rounds would be for a crop about to go.
    var canUndoSplit: Bool {
        guard let first = lastSplit.first, let page = page(first.page.id) else { return false }
        let current = spread(of: page)
        return current.map(\.id) == lastSplit.map(\.page.id) && !current.contains { p in
            p.status == .reviewed || recutting.contains(p.id) || queue.contains { $0.id == p.id && $0.status == .preparing }
        }
    }

    @discardableResult
    func undoSplit() -> Task<Void, Never>? {
        guard canUndoSplit, let first = lastSplit.first, let split = first.page.splitFraction, let page = page(first.page.id) else { return nil }
        return replaceReadings(spread(of: page), split: split, restoring: lastSplit)
    }

    /// A page not reviewed yet can be read again while it is not being read.
    func canReadAgain(_ id: PageID) -> Bool {
        page(id)?.status == .toReview && !recutting.contains(id) && !queue.contains { $0.id == id && $0.status == .reading }
    }

    @discardableResult
    func readAgain(_ id: PageID) -> Task<Void, Never>? {
        guard canReadAgain(id), let page = page(id) else { return nil }
        return replaceReadings([page])
    }

    /// Read Again, Adjust Split, Undo Split and prep changes to read pages replace the same data. The old crops stay
    /// authoritative until SQLite has both replacements. Undo re-cuts the unchanged original and restores the previous
    /// review work. A new crop has no prep: Adjust Split sends the pages through Prepare, and Undo renders their old
    /// steps on the re-cut crop (the same original, split and steps give the same image, so the restored boxes fit).
    func replaceReadings(_ current: [PageRecord], split: Double? = nil, restoring: [PageReading] = [],
                         prep change: PrepChange = .keep) -> Task<Void, Never>? {
        guard !managingLibrary, let services, let first = current.first else { return nil }
        let ids = Set(current.map(\.id)), images = services.images
        let selected = selectedPageID.flatMap { ids.contains($0) ? $0 : nil }
        if selected != nil, session?.hasWordDraft == true || session?.editingLine != nil {
            error = "Finish your current edit in Review before replacing these pages."
            return nil
        }
        let held = queue.filter { ids.contains($0.id) }
        // A prep change shows as Prepare; a re-cut or Read Again as "Cutting again…".
        let rowStatus: ImportItem.Status = split == nil && change != .keep ? .preparing : .waiting
        for i in queue.indices where ids.contains(queue[i].id) { queue[i].status = rowStatus }
        cancelPrepare(ids)
        recutting.formUnion(ids)
        let previousSession = session
        if selected != nil { closeSession() }
        let reprepare = (split != nil && restoring.isEmpty) || change == .again
        return Task {
            // New crops and prepared files: deleted again unless the change commits.
            var crops: [String] = []
            var committed = false
            defer {
                recutting.subtract(ids)
                if !committed {
                    for crop in crops { try? images.delete(crop) }
                    for row in held { setItem(row.id, row.status == .reading ? .queued : row.status) }
                    if let selected { restoreSession(previousSession, for: selected) }
                    if held.contains(where: { $0.status == .queued || $0.status == .reading }) { pump() }
                }
            }
            do {
                await flushWrites()
                var previous: [PageReading] = []
                var next = restoring.isEmpty ? current.map { page in
                    var page = page
                    page.status = .queued
                    page.transcript = nil
                    if reprepare { page.prep = nil }
                    return PageReading(page: page)
                } : restoring
                if let split {
                    guard let source = first.sourceImage, let old = first.splitFraction else { return }
                    crops = try await Task.detached {
                        try PhotoImport.resplit(original: source, quarterTurns: first.quarterTurns, from: old, to: split, library: images)
                    }.value
                    guard crops.count == current.count else { return }
                    for i in next.indices {
                        next[i].page.imageFile = crops[i]
                        next[i].page.splitFraction = split
                        if restoring.isEmpty {
                            let page = current[i]
                            var saved = PageReading(page: page)
                            saved.outputs = outputs[page.id] ?? []
                            saved.corrections = corrections.filter { $0.pageID == page.id }
                            saved.edits = try await services.store.lineEdits(for: page.id)
                            saved.words = try await services.store.wordBoxes(for: page.id)
                            saved.lines = try await services.store.lineBoxes(for: page.id)
                            previous.append(saved)
                        }
                    }
                    if !restoring.isEmpty {
                        let restored = next.map { ($0.page.imageFile, $0.page.prep) }
                        let preps = try await Task.detached {
                            try restored.map { crop, prep in try prep.map { try Self.prepared(crop: crop, steps: $0.steps, outcome: $0.outcome, images: images) } }
                        }.value
                        crops += preps.compactMap { $0?.file }
                        for i in next.indices { next[i].page.prep = preps[i] }
                    }
                } else if case let .use(steps, outcome) = change {
                    let files = next.map(\.page.imageFile)
                    let preps = try await Task.detached {
                        try files.map { try Self.prepared(crop: $0, steps: steps, outcome: outcome, images: images) }
                    }.value
                    crops += preps.compactMap(\.file)
                    for i in next.indices { next[i].page.prep = preps[i] }
                }
                if let selected, let previousSession, let line = previousSession.commentingLine {
                    let text = previousSession.commentDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !text.isEmpty {
                        let previous = previousSession.editingComment
                        var note = previous ?? Comment(anchor: .line(page: selected, line: line), text: text)
                        note.text = text
                        if note != previous {
                            setJournalNote(note, replacing: previous)
                            await flushWrites()
                            guard comments.contains(note) else { return }
                        }
                        previousSession.editingComment = nil
                        previousSession.commentingLine = nil
                        previousSession.commentDraft = ""
                    }
                }
                try await services.store.replaceReadings(next)
                committed = true
                // A prepared file goes with the change that replaced it, unless a page still uses it.
                for page in current {
                    if let file = page.prep?.file, !next.contains(where: { [$0.page.imageFile, $0.page.sourceImage, $0.page.prep?.file].contains(file) }),
                       !fileInUse(file, except: ids) { try? images.delete(file) }
                }
                if split != nil {
                    for page in current {
                        let file = page.imageFile
                        if !pages.contains(where: { $0.sourceImage == file || (!ids.contains($0.id) && $0.imageFile == file) }) {
                            try? images.delete(file)
                        }
                    }
                    undoManager?.removeAllActions(withTarget: splitUndoTarget)
                    lastSplit = previous
                    if !previous.isEmpty {
                        undoManager?.registerUndo(withTarget: splitUndoTarget) { [weak self] _ in
                            MainActor.assumeIsolated { _ = self?.undoSplit() }
                        }
                        undoManager?.setActionName("Adjust Split")
                    }
                } else {
                    for page in current { discardSplitUndo(for: page.id) }
                }
                if restoring.isEmpty { undoManager?.removeAllActions(withTarget: self) }
                for reading in next { applyReading(reading) }
                refreshDerived()
                recutting.subtract(ids)
                if reprepare {
                    prepare(next.map(\.page), read: split == nil || readOnImport)
                } else {
                    // Read Again and a confirmed prep change read the page even after a retake; Undo Split keeps it held.
                    enqueue(next.map(\.page), read: split == nil || readOnImport, hold: split != nil)
                }
                if selectedPageID == nil { select(page: reviewPages.first?.id) }
            } catch {
                self.error = Self.message(error)
            }
        }
    }

    func applyReading(_ reading: PageReading) {
        let p = reading.page
        setPage(p)
        outputs[p.id] = reading.outputs
        boxCache[p.id] = nil
        readTraces[p.id] = nil
        boxQueue.removeAll { $0 == p.id }
        boxesTried.remove(p.id)
        boxesFailed.remove(p.id)
        wordRects[p.id] = nil
        markRects[p.id] = nil
        marksTried[p.id] = nil
        corrections.removeAll { $0.pageID == p.id }
        corrections += reading.corrections
        if reading.edits.isEmpty { editedPages.remove(p.id) } else { editedPages.insert(p.id) }
        wholeLineEdits = wholeLineEdits.filter { !$0.hasPrefix("\(p.id)/") }
    }

    /// Puts pages back in line on Import: on their rows, else in a new batch.
    private func enqueue(_ pages: [PageRecord], read: Bool, hold: Bool) {
        place(pages) { self.lineStatus($0, read: read, hold: hold) }
        pump()
    }

    /// Each page's row gets `status(page)` and its thumbnail reloads; pages without a row go into a new batch.
    func place(_ pages: [PageRecord], _ status: (PageRecord) -> ImportItem.Status) {
        var batch: ImportBatch?
        for p in pages {
            if let i = queue.firstIndex(where: { $0.id == p.id }) {
                queue[i].revision += 1
                queue[i].status = status(p)
            } else {
                if batch == nil { batch = ImportBatch(notebookID: p.notebookID, started: Date()) }
                queue.append(ImportItem(id: p.id, status: status(p), batchID: batch!.id))
            }
        }
        if let batch { batches.append(batch) }
    }

    /// A page's row once it is through Prepare: ready when read, held after a retake (`hold`), else in line (or not read).
    func lineStatus(_ page: PageRecord, read: Bool, hold: Bool = true) -> ImportItem.Status {
        if page.status != .queued { return .ready }
        if hold, case .retake? = page.prep?.outcome { return .held }
        return read ? .queued : .waiting
    }

    /// Unread pages from an earlier launch go back on Import, as an "Earlier import" batch per notebook. A held page
    /// stays held; one never prepared is read as shot.
    func requeue() {
        let left = pages.filter { p in p.status == .queued && !queue.contains { $0.id == p.id } }
        for notebook in notebooks.reversed() where left.contains(where: { $0.notebookID == notebook.id }) {
            let batch = ImportBatch(notebookID: notebook.id)
            batches.insert(batch, at: 0)
            let rows = left.filter { $0.notebookID == notebook.id }.map {
                ImportItem(id: $0.id, status: lineStatus($0, read: readOnImport), batchID: batch.id)
            }
            queue.insert(contentsOf: rows, at: 0)
        }
        // ponytail: no Prepare on launch, so As Shot holds and nothing calls a model unasked. A page cut just before
        // quitting is read as shot; Prepare Earlier Pages… prepares it.
        pump()
    }

    /// Read, Retry and, for a held page, Read Anyway. Never for a page still in Prepare: it would be read as shot.
    func retry(_ id: ImportItem.ID) {
        guard !recutting.contains(id), retakeArriving != id, let i = queue.firstIndex(where: { $0.id == id }), queue[i].status != .preparing
        else { return }
        if retakePageID == id { retakePageID = nil }
        queue[i].status = .queued
        pump()
    }

    func retryOffline() {
        for i in queue.indices where queue[i].status.isOffline { queue[i].status = .queued }
        pump()
    }

    /// Read All (`which` = not read) and Retry Failed for one batch.
    func readBatch(_ id: UUID, where which: (ImportItem.Status) -> Bool) {
        for i in queue.indices where queue[i].batchID == id && which(queue[i].status) && !recutting.contains(queue[i].id) { queue[i].status = .queued }
        pump()
    }

    /// Clear: the batch's rows go; their pages stay.
    func clearBatch(_ id: UUID) {
        queue.removeAll { $0.batchID == id }
        batches.removeAll { $0.id == id }
    }

    /// Dismiss: a photo that could not be imported.
    func dismissItem(_ id: UUID) {
        queue.removeAll { $0.id == id }
        dropEmptyBatches()
    }

    // MARK: Reading

    /// Reads queued pages one at a time, in journal order, after probing which readers are available.
    func pump() {
        if readingProgress == nil { readingRun = [] }
        readingRun.formUnion(queue.filter { $0.status == .queued }.map(\.id))
        guard readingTask == nil else { return }
        readingTask = Task {
            await refreshAccounts()
            while !managingLibrary, let id = queue.filter({ $0.status == .queued }).compactMap({ page($0.id) }).min(by: { $0.order < $1.order })?.id {
                await read(id)
            }
            readingTask = nil
        }
    }

    func setItem(_ id: UUID, _ status: ImportItem.Status) {
        guard let i = queue.firstIndex(where: { $0.id == id }) else { return }
        queue[i].status = status
        if status == .reading { queue[i].started = Date() }
    }

    /// Both readers at once, then doubts and word boxes. A reader that turns out offline is marked so and the page
    /// goes to the next available one; with none left, the page waits for a retry.
    private func read(_ id: PageID) async {
        guard let services, let page = page(id), let photo = imageURL(page) else { setItem(id, .failed("The page photo is missing.")); return }
        // Undo Split can replace the crop while its reader is running. Ignore late replies, including failures.
        func currentCrop() -> Bool { !recutting.contains(id) && self.page(id)?.readFile == page.readFile }
        setItem(id, .reading)
        await flushWrites()
        // Readers get the library page file itself; they re-encode it for sending.
        let image = photo
        do {
            let input = await promptInput(excluding: id)
            guard currentCrop() else { return }
            var readers: Readers, tried: (Provider, Provider?)?, failure: String?
            // From an earlier pass or read of this page: an offline retry that runs only the second reader keeps it.
            var trace = readTraces[id]
            while true {
                // A pick that does not change after a reader went offline (the demo's fixed readers) waits too.
                guard let pick = services.readers(isAvailable), tried.map({ $0 != (pick.mainProvider, pick.secondProvider) }) ?? true else {
                    setItem(id, .offline); scheduleOfflineRetry(); return
                }
                readers = pick
                tried = (pick.mainProvider, pick.secondProvider)
                // A reading from the same reader is kept; one from a reader no longer picked for that role is read again.
                let jobs = [(ReaderRole.main, readers.main as (any Reader)?), (.second, readers.second)]
                    .compactMap { role, reader in reader.map { (role, $0) } }
                    .filter { output(id, $0.0)?.readerName != $0.1.name }
                var offline = false
                failure = nil
                readingWith = jobs.map(\.1.name)
                // A new trace when the traced reader reads again; a pass that asks only other readers keeps its thinking.
                if trace == nil || jobs.contains(where: { $0.1.name == trace?.reader }) { trace = ReadTrace(reader: jobs.first?.1.name ?? "") }
                let current = trace!
                if !jobs.isEmpty { readTraces[id] = current }
                // Progress comes on each reader's own thread, in order: one stream brings it to the main actor in that order.
                let (events, sink) = AsyncStream.makeStream(of: (reader: String, progress: ReadProgress).self)
                let tracing = Task { @MainActor in
                    for await event in events { current.apply(event.progress, from: event.reader) }
                }
                let results = await Self.readAll(jobs, image: image, prompts: input.prompts, attachments: input.examples + input.crops,
                                                 progress: { @Sendable reader, progress in sink.yield((reader, progress)) })
                sink.finish()
                await tracing.value
                current.finish()
                readingWith = []
                guard currentCrop() else { return }
                for (role, name, result) in results {
                    let provider = role == .main ? readers.mainProvider : readers.secondProvider
                    switch result {
                    case let .success(text):
                        let stats = name == current.reader ? current.stats.map { ", " + $0.logLine } ?? "" : ""
                        log.info("Page \(page.order): \(role.rawValue, privacy: .public) reader \(name, privacy: .public) answered\(stats, privacy: .public)")
                        let out = ReaderOutput(pageID: id, role: role, readerName: name, text: text)
                        // Retry skips cached readings. Only a committed response can be reused.
                        try await services.store.save(out)
                        guard currentCrop() else { return }
                        outputs[id, default: []].removeAll { $0.role == role }
                        outputs[id, default: []].append(out)
                        if let provider { setOnline(provider) }
                    case let .failure(error):
                        log.info("Page \(page.order): \(role.rawValue, privacy: .public) reader \(name, privacy: .public) \(error is ReaderError ? "offline" : "failed", privacy: .public)")
                        if case let ReaderError.unavailable(reason) = error {
                            offline = true
                            if let provider { accounts[account(provider)] = .offline(reason) }
                        } else {
                            failure = "\(name): \(Self.message(error))"
                        }
                    }
                }
                if !offline { break }
            }
            if let failure { setItem(id, .failed(failure)); return }
            guard let main = output(id, .main) else { setItem(id, .failed("No reading")); return }

            guard var current = self.page(id), current.status == .queued else {
                setItem(id, self.page(id) == nil ? .failed("The page was removed.") : .ready)
                return
            }

            try await services.store.finishReading(id, keepingSecond: readers.second != nil)
            guard currentCrop() else { return }
            if readers.second == nil { outputs[id] = [main] }
            current.status = .toReview
            setPage(current)
            if let started = queue.first(where: { $0.id == id })?.started { readDurations.append(Date().timeIntervalSince(started)) }
            setItem(id, .ready)
            // A reader just answered: pages that found none go back in line.
            for i in queue.indices where queue[i].status.isOffline { queue[i].status = .queued }
            if selectedPageID == nil { select(page: id) }
            // Reviewable now; the boxes show when located.
            boxCache[id] = nil
            wordRects[id] = nil
            boxesFailed.remove(id)
            locateBoxes(id)
        } catch {
            if currentCrop() { setItem(id, .failed(Self.message(error))) }
        }
    }

    /// `progress` gets each reader's name with what it reports, on that reader's thread.
    nonisolated private static func readAll(_ jobs: [(ReaderRole, any Reader)], image: URL, prompts: (main: String, second: String),
                                            attachments: [URL], progress: @escaping @Sendable (String, ReadProgress) -> Void)
        async -> [(ReaderRole, String, Result<String, any Error>)] {
        await withTaskGroup(of: (ReaderRole, String, Result<String, any Error>).self) { group in
            for (role, reader) in jobs {
                let prompt = role == .main ? prompts.main : prompts.second, name = reader.name
                group.addTask {
                    do {
                        let text = try await reader.read(image: image, prompt: prompt, attachments: attachments) { progress(name, $0) }
                        return (role, name, .success(text))
                    } catch { return (role, name, .failure(error)) }
                }
            }
            return await group.reduce(into: []) { $0.append($1) }
        }
    }

    /// The prompt with worked examples (the most corrected of the last reviewed pages, their images in the same order),
    /// what your fixes taught (`ReaderContext`, main reader only), then the signifier crops.
    private func promptInput(excluding id: PageID) async -> (prompts: (main: String, second: String), examples: [URL], crops: [URL]) {
        let count = UserDefaults.standard.object(forKey: "examplePages") as? Int ?? 3
        let useGlossary = UserDefaults.standard.object(forKey: "useGlossary") as? Bool ?? true
        let learn = UserDefaults.standard.object(forKey: ReaderSettings.learnFromFixes) as? Bool ?? true
        let reviewed = pages.filter { $0.status == .reviewed && $0.id != id }
        let picked = Set(Learning.examplePages(reviewed: reviewed.map(\.id), corrections: corrections, count: count, byFixes: learn))
        var examples: [ParsedPage] = [], images: [URL] = []
        for page in reviewed where picked.contains(page.id) {
            guard let url = imageURL(page), FileManager.default.fileExists(atPath: url.path) else { continue }
            images.append(url)
            examples.append(ParsedPage(parsing: page.transcript ?? "", profile: profile))
        }
        // Reviewed pages' readings are not kept in memory: the last 10 main readings for the calibration line.
        var readings: [PageID: ParsedPage] = [:]
        for page in reviewed.suffix(learn ? 10 : 0) {
            if let main = try? await services?.store.readerOutputs(for: page.id).first(where: { $0.role == .main }) {
                readings[page.id] = ParsedPage(parsing: main.text, profile: profile)
            }
        }
        let context = Learning.context(learn: learn, useGlossary: useGlossary, corrections: corrections, documents: days,
                                       glossary: glossary, mainReadings: readings)
        let crops = profile.signifiers.flatMap(\.exampleCropIDs).compactMap { try? services?.images.cropURL(for: $0) }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
        return (ReaderPrompt.prompts(profile: profile, glossary: useGlossary ? glossary : [], examples: examples, context: context), images, crops)
    }

    // MARK: Word boxes

    /// Queues a page for the grounding model after reading (or reading again); no page restarts the queue. Pages are
    /// located one at a time, in the background; Ollama calls queue behind an Ollama reader's, so reading the next page
    /// waits for at most one. While Ollama is down the queue waits for the box timer.
    func locateBoxes(_ id: PageID? = nil) {
        if let id, !boxQueue.contains(id) { boxQueue.append(id) }
        guard boxTask == nil, !boxRetryScheduled, !boxModelMissing, services?.locator() != nil else { return }
        boxTask = Task {
            // Taken off before locating, so a page queued again meanwhile (its reading changed) is located again.
            while !boxQueue.isEmpty {
                let id = boxQueue.removeFirst()
                let next = await locate(id)
                if Task.isCancelled { return } // the setting changed; its own pass took over
                guard next else {
                    if !boxQueue.contains(id) { boxQueue.insert(id, at: 0) }
                    break
                }
            }
            boxTask = nil
        }
    }

    /// Pages to review with no line anchors stored: read before this code, or located while Ollama was down. Run at
    /// launch, when the Word boxes setting changes, and on the box timer while Ollama is down.
    // ponytail: a page the model cannot box at all stores nothing, so it is asked again once per launch.
    func locateMissingBoxes() {
        guard let services, services.locator() != nil, !boxModelMissing else { return }
        Task {
            for page in pages where page.status == .toReview && !boxesTried.contains(page.id) {
                if await storedBoxes(page.id).lines.isEmpty { locateBoxes(page.id) }
            }
            locateBoxes()
        }
    }

    /// Settings › Readers › Word boxes changed. Off drops the open page's boxes at once and any result still in flight;
    /// a model (again) shows the stored boxes and locates the pages missing them.
    func boxSettingChanged() {
        boxTask?.cancel()
        boxTask = nil
        boxQueue.removeAll()
        boxModelMissing = false
        wordRects = [:] // another model's answers
        if let session {
            if services?.locator() == nil {
                session.attach(PageBoxes())
            } else {
                Task {
                    let boxes = await storedBoxes(session.page.id)
                    if self.session === session, services?.locator() != nil { session.attach(boxes) }
                }
            }
        }
        locateMissingBoxes()
    }

    /// Locates and stores one page's boxes. False stops the queue: Ollama is down (kept for the box timer) or the model
    /// is missing. A page that fails is skipped until the next launch; one removed, or reached after the setting
    /// changed, is dropped; one whose reading changed meanwhile goes to the back of the queue.
    private func locate(_ id: PageID) async -> Bool {
        guard let services, let locator = services.locator(), let page = page(id), page.status == .toReview,
              let main = output(id, .main), let url = imageURL(page) else { return true }
        // Located since it was queued (a page can be queued twice while one is in flight).
        guard await storedBoxes(id).lines.isEmpty else { return true }
        let second = output(id, .second)
        let build = makeReview(page: page, main: main, second: second)
        let total = build.items.count { $0.kind == .mark || ($0.kind == .words && !$0.tokens.isEmpty) }
        locating = (id, 0, total)
        defer { if locating?.id == id { locating = nil } }
        do {
            let boxes = try await Self.locate(build.items, page: build.parsed, locator: locator, image: url) { done in
                Task { @MainActor in if self.locating?.id == id { self.locating?.done = done } }
            }
            guard !Task.isCancelled, services.locator() != nil, !removingPages.contains(id),
                  !recutting.contains(id), self.page(id)?.readFile == page.readFile else { return true }
            // Its reading changed meanwhile (read again, or marks relabelled): located again from the new one.
            guard output(id, .main) == main, output(id, .second) == second else {
                if !boxQueue.contains(id) { boxQueue.append(id) }
                return true
            }
            boxesTried.insert(id)
            if boxes.lines.isEmpty { boxesFailed.insert(id) } // asked again at the next launch
            // Asked for, found or not: `markRect` does not ask for these marks again.
            marksTried[id, default: []].formUnion(build.items.filter { $0.kind == .mark }.map(\.line))
            log.info("Page \(page.order): \(build.items.count) doubt(s), \(boxes.lines.count) line anchor(s) and \(boxes.words.count) box(es) saved")
            boxCache[id] = boxes
            markRects[id] = nil
            // Queued with the other writes, so a split adjusted after this check deletes these rows with the page.
            write { store in
                try await store.saveWordBoxes(boxes.words, for: id)
                try await store.saveLineBoxes(boxes.lines, for: id) // last: line anchors mark the page as boxed
            }
            if let session, session.page.id == id { session.attach(boxes) }
            return true
        } catch {
            // A changed setting cancelled it: an old model's error says nothing about the new one.
            if Task.isCancelled || error is CancellationError { return true }
            switch error as? LocatorError {
            case .unavailable?:
                log.info("Page \(page.order): grounding model unavailable")
                scheduleBoxRetry()
                return false
            case .notInstalled?:
                log.info("Grounding model not installed")
                boxModelMissing = true
                return false
            default:
                log.info("Page \(page.order): word boxes failed")
                boxesTried.insert(id)
                boxesFailed.insert(id)
                return true
            }
        }
    }

    // MARK: Box status and on-demand boxes

    /// Where a page's word boxes stand, for the list and the photo. nil for a page not read yet, or a reviewed page
    /// never located (`locateWord` boxes its lines when a word is clicked).
    func boxStatus(_ id: PageID) -> BoxStatus? {
        guard let page = page(id), page.status != .queued else { return nil }
        if services?.locator() == nil { return .off }
        if boxCache[id]?.lines.isEmpty == false { return .done }
        if boxModelMissing { return .modelMissing }
        if let locating, locating.id == id { return .pending(done: locating.done, total: locating.total) }
        if boxesFailed.contains(id) { return .failed }
        if boxRetryScheduled { return .waitingForOllama }
        return page.status == .toReview || boxQueue.contains(id) ? .pending(done: 0, total: 0) : nil
    }

    /// The reading run for the sidebar: pages done of those queued since the readers were last idle, how many of them
    /// have their boxes located, and how many doubt boxes they got. nil when idle.
    var readingProgress: ReadingProgress? {
        guard !readingRun.isEmpty else { return nil }
        let inLine = queue.count { readingRun.contains($0.id) && ($0.status == .queued || $0.status == .reading || $0.status.isOffline) }
        let boxing = locating.map { readingRun.contains($0.id) } == true || boxQueue.contains(where: readingRun.contains)
        guard inLine > 0 || boxing else { return nil }
        let boxed = readingRun.compactMap { boxCache[$0] }.filter { !$0.lines.isEmpty }
        // Done = out of line: read, failed, or its row cleared or removed, so the count always reaches the total.
        return ReadingProgress(read: readingRun.count - inLine, total: readingRun.count, located: boxed.count,
                               boxes: boxed.reduce(0) { $0 + $1.words.count })
    }

    /// The grounding model's name while it places boxes (the pipeline or a clicked word); nil when idle or Off.
    var placingWith: String? {
        locating != nil || placingOnDemand > 0 ? boxModelSetting : nil
    }

    /// The box of any word span (one nobody flagged, clicked in Review), grounded on demand in its line crop like a
    /// doubt. Uses the page's stored line anchors (`WordBoxPlan`): a page with nothing else to box gets its lines boxed
    /// now and stored; one whose doubts are not located yet goes first in the pipeline's queue and this returns nil (the
    /// anchors come with its doubts); one whose lines failed this launch returns nil until the next. nil quickly when boxes are Off,
    /// the model is missing, Ollama is down, `tokens` is empty (an insertion: use `lineCrop`) or the line has no anchor;
    /// nil too when the model did not find it. Results, nil included, are kept for this launch.
    func locateWord(page id: PageID, line: Int, tokens: Range<Int>) async -> NormalizedRect? {
        let key = Self.wordKey(line, tokens)
        if let hit = wordRects[id]?[key] { return hit }
        guard !tokens.isEmpty, let services, let locator = services.locator(), !boxModelMissing, !boxRetryScheduled,
              let page = page(id), page.status != .queued, let url = imageURL(page) else { return nil }
        let parsed: ParsedPage, doubtsPending: Bool
        if page.status == .reviewed {
            parsed = session?.page.id == id ? session!.parsed : ParsedPage(parsing: page.transcript ?? "", profile: profile)
            doubtsPending = false
        } else if let main = output(id, .main) {
            let build = makeReview(page: page, main: main, second: output(id, .second))
            parsed = build.parsed
            doubtsPending = build.items.contains { $0.kind == .mark || ($0.kind == .words && !$0.tokens.isEmpty) }
        } else {
            return nil
        }
        guard parsed.lines.indices.contains(line) else { return nil }
        let stored = await storedBoxes(id)
        switch WordBoxPlan.plan(hasAnchors: !stored.lines.isEmpty, doubtsPending: doubtsPending, linesFailed: boxesFailed.contains(id),
                                lineCallInFlight: locating?.id == id || anchoring.contains(id)) {
        case .ground: break
        case .anchorFirst: anchoring.insert(id)
        case .none: return nil
        case .waitForPipeline:
            boxQueue.removeAll { $0 == id }
            boxQueue.insert(id, at: 0)
            locateBoxes()
            return nil
        }
        defer { if stored.lines.isEmpty { anchoring.remove(id) } }
        placingOnDemand += 1
        defer { placingOnDemand -= 1 }
        let text = pageText(page), setting = boxModelSetting
        let flag = DoubtFlag(line: line, tokens: tokens, reason: .unclear)
        // Unstructured, so a view that goes away meanwhile does not cancel the call; the answer is kept.
        let call = Task { try await locator.boxes(for: [flag], page: parsed, image: url, lines: stored.lines) }
        let located: LocatedBoxes
        do {
            located = try await call.value
        } catch {
            guard boxModelSetting == setting else { return nil } // an old model's error
            switch error as? LocatorError {
            case .unavailable?: scheduleBoxRetry()
            case .notInstalled?: boxModelMissing = true
            default: wordRects[id, default: [:]][key] = .some(nil) // failed: not asked again this launch
            }
            return nil
        }
        // Off, another model, or the page read again, rewritten or removed meanwhile: dropped.
        guard services.locator() != nil, boxModelSetting == setting, !removingPages.contains(id), !recutting.contains(id),
              let now = self.page(id), now.readFile == page.readFile, pageText(now) == text else { return nil }
        if stored.lines.isEmpty, located.lines.isEmpty { boxesFailed.insert(id) } // not n line calls per click; next launch
        if stored.lines.isEmpty, !located.lines.isEmpty, boxCache[id]?.lines.isEmpty != false {
            var boxes = boxCache[id] ?? stored
            boxes.lines = located.lines
            boxCache[id] = boxes
            let lines = located.lines
            write { store in try await store.saveLineBoxes(lines, for: id) }
        }
        let rect = located.doubts.first ?? nil
        wordRects[id, default: [:]][key] = .some(rect)
        return rect
    }

    /// A line's padded anchor (`WordLocator.lineCrop`): what to show zoomed for a word with no box, or where an insertion
    /// goes. nil when boxes are Off or the line has no stored anchor.
    func lineCrop(page id: PageID, line: Int) -> NormalizedRect? {
        guard services?.locator() != nil, let lines = boxCache[id]?.lines, let anchor = lines[line] else { return nil }
        return WordLocator.lineCrop(anchor, among: lines)
    }

    /// Its own retry, not the readers': that one probes every reader account, which is too much to run every minute for
    /// a Mac that never starts Ollama. With boxes Off it finds nothing to do and stops.
    func scheduleBoxRetry() {
        guard !boxRetryScheduled else { return }
        boxRetryScheduled = true
        Task {
            try? await Task.sleep(for: .seconds(60))
            boxRetryScheduled = false
            locateMissingBoxes()
        }
    }

    /// Offline pages retry every minute until their reader is back.
    private func scheduleOfflineRetry() {
        guard !retryScheduled else { return }
        retryScheduled = true
        Task {
            try? await Task.sleep(for: .seconds(60))
            retryScheduled = false
            retryOffline()
        }
    }

    // MARK: Accounts

    func account(_ provider: Provider) -> Account {
        switch provider {
        case .claude: ReaderSettings.usesClaudeKey ? .claudeKey : .claudeSubscription
        case .codex: .codex
        case .ollama: .ollama
        case .openRouter: .openRouter
        }
    }

    /// Unknown counts as available: the read finds out, and marks the account offline.
    func isAvailable(_ provider: Provider) -> Bool { accounts[account(provider)]?.isReady ?? true }

    private func setOnline(_ provider: Provider) {
        if case .offline = accounts[account(provider)] { accounts[account(provider)] = nil }
    }

    /// Probes every provider; run when Settings opens.
    func refreshAccounts() async {
        guard services?.usesLiveAccounts == true else { return }
        async let claude = ClaudeCLIReader().status()
        async let codex = CodexCLIReader().status()
        async let ollama = OllamaReader().status()
        async let models = (try? OllamaReader().models()) ?? []
        let waiting = accounts[.claudeSubscription] == .waitingForBrowser
        let probed: [Account: ReaderStatus] = [
            .claudeSubscription: await claude, .claudeKey: AnthropicAPIReader().status(), .codex: await codex,
            .ollama: await ollama, .openRouter: OpenRouterReader(model: "").status(),
        ]
        accounts = probed
        if waiting { accounts[.claudeSubscription] = .waitingForBrowser }
        ollamaModels = await models
        // Pulled since it was found missing: locate again without waiting for a relaunch.
        if boxModelMissing, ollamaModels.contains(where: { $0.name == boxModelSetting }) {
            boxModelMissing = false
            locateMissingBoxes()
        }
    }

    /// Settings › Readers › Claude › Subscription: the CLI opens the browser; status is probed again after.
    func signInClaude() {
        guard services?.usesLiveAccounts == true else { return }
        UserDefaults.standard.set("subscription", forKey: ReaderSettings.claudeMode)
        guard accounts[.claudeSubscription]?.isReady != true, accounts[.claudeSubscription] != .waitingForBrowser else { return }
        accounts[.claudeSubscription] = .waitingForBrowser
        Task {
            do { try await ClaudeCLIReader().signIn() } catch { self.error = Self.message(error) }
            accounts[.claudeSubscription] = await ClaudeCLIReader().status()
        }
    }

    /// Keys go to the Keychain only; the app never shows a stored key.
    func saveKey(_ key: String, for account: Account) {
        guard services?.usesLiveAccounts == true else { return }
        do {
            try Keychain().save(key, account: account == .openRouter ? Keychain.openRouter : Keychain.anthropic)
            if account == .claudeKey { UserDefaults.standard.set("apiKey", forKey: ReaderSettings.claudeMode) }
            accounts[account] = .signedIn
        } catch {
            self.error = Self.message(error)
        }
    }

    func removeKey(for account: Account) {
        guard services?.usesLiveAccounts == true else { return }
        do {
            try Keychain().delete(account: account == .openRouter ? Keychain.openRouter : Keychain.anthropic)
            accounts[account] = .noKey
        } catch {
            self.error = Self.message(error)
        }
    }

}

/// A page's word boxes, for `AppModel.boxStatus`.
enum BoxStatus: Equatable {
    /// Queued or being located: `done` of the page's `total` word and mark doubts asked for, found or not (0 of 0 while
    /// queued; 0 of n while its lines are boxed).
    case pending(done: Int, total: Int)
    /// Ollama is down: retried on the 60 s box timer.
    case waitingForOllama
    /// The Word boxes model is not installed: waits for the setting to change, the model to appear, or the next launch.
    case modelMissing
    /// This launch could not box it; asked again at the next launch.
    case failed
    /// Located: its doubts' boxes (if found) are stored, and its line anchors serve `locateWord`.
    case done
    /// Settings › Readers › Word boxes is Off.
    case off
}

/// The current Import batch (`AppModel.readingProgress`).
struct ReadingProgress: Equatable {
    /// Pages out of line: read, failed, or no longer on Import.
    var read: Int
    var total: Int
    /// Pages of the batch with their boxes located.
    var located: Int
    /// Doubt boxes placed on those pages.
    var boxes: Int
}
