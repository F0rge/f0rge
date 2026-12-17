import Foundation

/// `PageStore` in one SQLite file. Opening creates the parent folder (owner-only), makes the database owner-only,
/// and runs pending migrations after copying an existing database to `<name>.before-v<latest>`.
public actor SQLiteStore: PageStore {
    private let db: Database
    /// Migrations applied by this open; 0 when the file was already current.
    nonisolated let appliedMigrations: Int

    public init(url: URL) throws {
        let fm = FileManager.default
        try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        db = try Database(url: url)
        // Before WAL mode: SQLite gives -wal and -shm the main file's permissions when it creates them.
        for path in [url.path, url.path + "-wal", url.path + "-shm"] where fm.fileExists(atPath: path) {
            try fm.setAttributes([.posixPermissions: 0o600], ofItemAtPath: path)
        }
        // secure_delete = ON also zeroes freed overflow pages (macOS defaults to FAST, which leaves them), so deleted transcripts do not linger.
        try db.execute("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")
        let version = try Schema.version(db)
        if version > 0, version < Schema.latestVersion { try Self.backUp(db, url) }
        appliedMigrations = try Schema.migrate(db)
    }

    /// The copy taken before migrating an existing database, e.g. `journal.sqlite.before-v2` for an upgrade to version 2.
    static func backupURL(for url: URL) -> URL {
        url.deletingLastPathComponent().appending(path: "\(url.lastPathComponent).before-v\(Schema.latestVersion)")
    }

    /// Writes a consistent copy with `VACUUM INTO`, then removes older `.before-v*` copies; throws (so nothing migrates) if the copy fails.
    private static func backUp(_ db: Database, _ url: URL) throws {
        let fm = FileManager.default
        let backup = backupURL(for: url)
        try? fm.removeItem(at: backup) // left by an earlier open whose migration failed; the database is unchanged since
        try db.run("VACUUM INTO ?", [backup.path])
        try fm.setAttributes([.posixPermissions: 0o600], ofItemAtPath: backup.path)
        let prefix = url.lastPathComponent + ".before-v"
        for name in try fm.contentsOfDirectory(atPath: url.deletingLastPathComponent().path)
        where name.hasPrefix(prefix) && name != backup.lastPathComponent {
            try fm.removeItem(at: url.deletingLastPathComponent().appending(path: name))
        }
    }

    // MARK: Pages

    public func pages() throws -> [PageRecord] { try pages(matching: nil) }

    private func pages(matching id: PageID?) throws -> [PageRecord] {
        try db.query("""
            SELECT id, sort_order, image_file, type, status, transcript, imported_at, notebook_id,
                   source_image, quarter_turns, split_fraction, side, prep
            FROM pages \(id == nil ? "" : "WHERE id = ?") ORDER BY sort_order, rowid
            """, id.map { [$0] } ?? []) { r in
            PageRecord(id: try r.uuid(0), notebookID: try r.uuid(7), order: r.int(1), imageFile: r.text(2), type: try Self.decode(PageType.self, r.text(3)),
                       status: try Self.decode(PageStatus.self, r.text(4)), transcript: r.optionalText(5), importedAt: r.date(6),
                       sourceImage: r.optionalText(8), quarterTurns: r.int(9), splitFraction: r.isNull(10) ? nil : r.double(10), side: r.optionalInt(11),
                       prep: try r.optionalText(12).map { try Self.fromJSON(PagePrep.self, $0) })
        }
    }

    /// An older copy in Review must not undo a move or a change of reading order.
    public func save(_ page: PageRecord) throws {
        try upsert("pages", key: ["id"], keep: ["sort_order", "notebook_id"], [
            "id": page.id, "notebook_id": page.notebookID, "sort_order": page.order, "image_file": page.imageFile, "type": page.type.rawValue,
            "status": page.status.rawValue, "transcript": page.transcript, "imported_at": page.importedAt,
            "source_image": page.sourceImage, "quarter_turns": page.quarterTurns, "split_fraction": page.splitFraction, "side": page.side,
            "prep": try page.prep.map { try Self.json($0) },
        ])
    }

    public func reorderReviewedPages(notebookID: UUID, expected: [PageID], ordered: [PageID]) throws {
        try db.transaction {
            guard try notebooks().contains(where: { $0.id == notebookID }) else { throw PageOrderError.staleOrder }
            let changes = try ReviewedPageOrder.assignments(in: pages(), notebookID: notebookID, expected: expected, ordered: ordered)
            guard !changes.isEmpty else { return }
            for change in changes {
                try db.run("UPDATE pages SET sort_order = ? WHERE id = ?", [change.order, change.id])
            }
            try writeDays(JournalDocument.days(from: pages(), profile: profile()))
        }
    }

    public func movePage(id: PageID, from: UUID, to: UUID) throws -> PageRecord {
        try db.transaction {
            let moved = try PageRecord.moved(id: id, from: from, to: to, notebooks: notebooks(), pages: pages())
            try db.run("UPDATE pages SET notebook_id = ?, sort_order = ? WHERE id = ?", [to, moved.order, id])
            try writeDays(JournalDocument.days(from: pages(), profile: profile()))
            return moved
        }
    }

    /// Check the confirmed selection under the write lock. Only after commit may the caller remove unused files.
    public func removeFromLibrary(notebookID: UUID?, expectedPages: Set<PageID>) throws -> LibraryRemoval {
        try db.transaction {
            let books = try notebooks()
            let unusedImages = try LibraryRemoval.unusedImages(notebookID: notebookID, expectedPages: expectedPages,
                                                               notebooks: books, pages: pages())
            if let notebookID {
                try db.run("DELETE FROM pages WHERE notebook_id = ?", [notebookID])
                try db.run("DELETE FROM notebooks WHERE id = ?", [notebookID])
                if books.count == 1 { _ = try createNotebook(name: "Notebook 1") }
            } else if let id = expectedPages.first {
                try deletePage(id: id)
            }
            try writeDays(JournalDocument.days(from: pages(), profile: profile()))
            return try LibraryRemoval(notebooks: notebooks(), unusedImages: unusedImages)
        }
    }

    /// Children go by `ON DELETE CASCADE`.
    public func deletePage(id: PageID) throws {
        try db.run("DELETE FROM pages WHERE id = ?", [id])
    }

    // MARK: Reader outputs

    public func replaceReadings(_ readings: [PageReading]) throws {
        try db.transaction {
            for reading in readings {
                let id = reading.page.id
                try reading.validate(against: pages(matching: id).first)
                try save(reading.page)
                try deleteReaderOutputs(for: id)
                try db.run("DELETE FROM corrections WHERE page_id = ?", [id])
                try db.run("DELETE FROM line_edits WHERE page_id = ?", [id])
                for output in reading.outputs { try save(output) }
                for correction in reading.corrections { try save(correction) }
                for edit in reading.edits { try save(edit) }
                try writeWordBoxes(reading.words, for: id)
                try writeLineBoxes(reading.lines, for: id)
            }
        }
    }

    public func finishReading(_ id: PageID, keepingSecond: Bool) throws {
        try db.transaction {
            guard try readerOutputs(for: id).contains(where: { $0.role == .main }) else { throw ReaderFailure("No saved reading.") }
            if !keepingSecond {
                try db.run("DELETE FROM reader_outputs WHERE page_id = ? AND role = ?", [id, ReaderRole.second.rawValue])
            }
            try db.run("UPDATE pages SET status = ? WHERE id = ?", [PageStatus.toReview.rawValue, id])
        }
    }

    public func readerOutputs(for page: PageID) throws -> [ReaderOutput] {
        try db.query("SELECT page_id, role, reader_name, text, created_at FROM reader_outputs WHERE page_id = ? ORDER BY rowid", [page]) { r in
            ReaderOutput(pageID: try r.uuid(0), role: try Self.decode(ReaderRole.self, r.text(1)), readerName: r.text(2), text: r.text(3), createdAt: r.date(4))
        }
    }

    public func save(_ output: ReaderOutput) throws {
        try upsert("reader_outputs", key: ["page_id", "role"], [
            "page_id": output.pageID, "role": output.role.rawValue, "reader_name": output.readerName,
            "text": output.text, "created_at": output.createdAt,
        ])
    }

    public func deleteReaderOutputs(for page: PageID) throws {
        try db.run("DELETE FROM reader_outputs WHERE page_id = ?", [page])
    }

    // MARK: Corrections and line edits

    public func corrections() throws -> [CorrectionRecord] {
        try db.query("""
            SELECT id, page_id, line, token_start, token_end, main_reading, second_reading, final, resolution,
                   box_x, box_y, box_width, box_height, timestamp
            FROM corrections ORDER BY rowid
            """) { r in
            CorrectionRecord(
                id: try r.uuid(0), pageID: try r.uuid(1), line: r.int(2), tokens: r.int(3)..<r.int(4), mainReading: r.text(5),
                secondReading: r.optionalText(6), final: r.text(7), resolution: try Self.decode(Resolution.self, r.text(8)),
                wordBox: r.isNull(9) ? nil : NormalizedRect(x: r.double(9), y: r.double(10), width: r.double(11), height: r.double(12)),
                timestamp: r.date(13))
        }
    }

    public func save(_ c: CorrectionRecord) throws {
        try upsert("corrections", key: ["id"], [
            "id": c.id, "page_id": c.pageID, "line": c.line, "token_start": c.tokens.lowerBound, "token_end": c.tokens.upperBound,
            "main_reading": c.mainReading, "second_reading": c.secondReading, "final": c.final, "resolution": c.resolution.rawValue,
            "box_x": c.wordBox?.x, "box_y": c.wordBox?.y, "box_width": c.wordBox?.width, "box_height": c.wordBox?.height,
            "timestamp": c.timestamp,
        ])
    }

    public func deleteCorrection(id: UUID) throws {
        try db.run("DELETE FROM corrections WHERE id = ?", [id])
    }

    public func changeCorrections(deleting: [UUID], saving: [CorrectionRecord], edit: LineEdit?) throws {
        try db.transaction {
            for id in deleting { try deleteCorrection(id: id) }
            for c in saving { try save(c) }
            if let edit { try save(edit) }
        }
    }

    public func lineEdits(for page: PageID) throws -> [LineEdit] {
        try db.query("SELECT id, page_id, line, before, after, timestamp FROM line_edits WHERE page_id = ? ORDER BY rowid", [page]) { r in
            LineEdit(id: try r.uuid(0), pageID: try r.uuid(1), line: r.int(2), before: r.text(3), after: r.text(4), timestamp: r.date(5))
        }
    }

    public func save(_ edit: LineEdit) throws {
        try upsert("line_edits", key: ["id"], [
            "id": edit.id, "page_id": edit.pageID, "line": edit.line, "before": edit.before, "after": edit.after, "timestamp": edit.timestamp,
        ])
    }

    // MARK: Word boxes

    public func saveWordBoxes(_ boxes: [WordBox], for page: PageID) throws {
        try db.transaction { try writeWordBoxes(boxes, for: page) }
    }

    private func writeWordBoxes(_ boxes: [WordBox], for page: PageID) throws {
        try db.run("DELETE FROM word_boxes WHERE page_id = ?", [page])
        for (i, b) in boxes.enumerated() {
            try db.run("INSERT INTO word_boxes (page_id, position, text, line, x, y, width, height) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                       [page, i, b.text, b.line, b.rect.x, b.rect.y, b.rect.width, b.rect.height])
        }
    }

    public func wordBoxes(for page: PageID) throws -> [WordBox] {
        try db.query("SELECT text, line, x, y, width, height FROM word_boxes WHERE page_id = ? ORDER BY position", [page]) { r in
            WordBox(text: r.text(0), rect: NormalizedRect(x: r.double(2), y: r.double(3), width: r.double(4), height: r.double(5)), line: r.int(1))
        }
    }

    public func saveLineBoxes(_ boxes: [Int: NormalizedRect], for page: PageID) throws {
        try db.transaction { try writeLineBoxes(boxes, for: page) }
    }

    private func writeLineBoxes(_ boxes: [Int: NormalizedRect], for page: PageID) throws {
        try db.run("DELETE FROM line_boxes WHERE page_id = ?", [page])
        for (line, r) in boxes {
            try db.run("INSERT INTO line_boxes (page_id, line, x, y, width, height) VALUES (?, ?, ?, ?, ?, ?)",
                       [page, line, r.x, r.y, r.width, r.height])
        }
    }

    public func lineBoxes(for page: PageID) throws -> [Int: NormalizedRect] {
        let rows = try db.query("SELECT line, x, y, width, height FROM line_boxes WHERE page_id = ?", [page]) { r in
            (r.int(0), NormalizedRect(x: r.double(1), y: r.double(2), width: r.double(3), height: r.double(4)))
        }
        return Dictionary(uniqueKeysWithValues: rows)
    }

    // MARK: Comments

    public func comments() throws -> [Comment] {
        try db.query("SELECT id, page_id, line, day_year, day_month, day_day, text, created_at, notebook_id FROM comments ORDER BY rowid") { r in
            let anchor: Comment.Anchor = r.isNull(1)
                ? .day(JournalDate(year: r.int(3), month: r.int(4), day: r.int(5)), notebookID: try r.uuid(8))
                : .line(page: try r.uuid(1), line: r.int(2))
            return Comment(id: try r.uuid(0), anchor: anchor, text: r.text(6), createdAt: r.date(7))
        }
    }

    public func save(_ comment: Comment) throws {
        var page: PageID?, line: Int?, day: JournalDate?, notebookID: UUID?
        switch comment.anchor {
        case let .line(p, l): (page, line) = (p, l)
        case let .day(d, id):
            // A retained note of a deleted notebook must never be reassigned to another notebook.
            guard try db.query("SELECT 1 FROM notebooks WHERE id = ?", [id], { $0.int(0) }).first != nil else {
                throw SQLiteError.foreignKey
            }
            (day, notebookID) = (d, id)
        }
        try upsert("comments", key: ["id"], [
            "id": comment.id, "page_id": page, "line": line, "day_year": day?.year, "day_month": day?.month, "day_day": day?.day,
            "notebook_id": notebookID, "text": comment.text, "created_at": comment.createdAt,
        ])
    }

    public func deleteComment(id: UUID) throws {
        try db.run("DELETE FROM comments WHERE id = ?", [id])
    }

    // MARK: Glossary

    public func glossary() throws -> [GlossaryEntry] {
        try db.query("SELECT id, term, kind, misreads, mode, note FROM glossary_entries ORDER BY rowid") { r in
            GlossaryEntry(id: try r.uuid(0), term: r.text(1), kind: try Self.decode(GlossaryKind.self, r.text(2)),
                          misreads: try Self.fromJSON([String].self, r.text(3)), mode: try Self.decode(GlossaryMode.self, r.text(4)),
                          note: r.optionalText(5))
        }
    }

    public func save(_ entry: GlossaryEntry) throws {
        try upsert("glossary_entries", key: ["id"], [
            "id": entry.id, "term": entry.term, "kind": entry.kind.rawValue, "misreads": try Self.json(entry.misreads),
            "mode": entry.mode.rawValue, "note": entry.note,
        ])
    }

    public func deleteGlossaryEntry(id: UUID) throws {
        try db.run("DELETE FROM glossary_entries WHERE id = ?", [id])
    }

    public func dismissedSuggestions() throws -> [DismissedSuggestion] {
        try db.query("SELECT term, misreads_key FROM dismissed_suggestions ORDER BY rowid") { r in
            DismissedSuggestion(term: r.text(0), misreadsKey: r.text(1))
        }
    }

    public func dismiss(_ suggestion: DismissedSuggestion) throws {
        try db.run("INSERT OR IGNORE INTO dismissed_suggestions (term, misreads_key) VALUES (?, ?)", [suggestion.term, suggestion.misreadsKey])
    }

    // MARK: Notebooks

    public func notebooks() throws -> [Notebook] {
        try db.query("SELECT id, name FROM notebooks ORDER BY created_order") { r in Notebook(id: try r.uuid(0), name: r.text(1)) }
    }

    public func createNotebook(name: String) throws -> Notebook {
        let notebook = Notebook(name: name)
        try db.run("INSERT INTO notebooks (id, name, created_order) VALUES (?, ?, (SELECT COALESCE(MAX(created_order), -1) + 1 FROM notebooks))",
                   [notebook.id, name])
        return notebook
    }

    public func renameNotebook(id: UUID, to name: String) throws {
        try db.run("UPDATE notebooks SET name = ? WHERE id = ?", [name, id])
    }

    // MARK: Profile

    /// `JournalProfile.default` until a profile is saved.
    public func profile() throws -> JournalProfile { try Self.readProfile(db) }

    static func readProfile(_ db: Database) throws -> JournalProfile {
        try db.query("SELECT date_format, signifiers, page_types FROM profile WHERE id = 1") { r in
            JournalProfile(signifiers: try Self.fromJSON([Signifier].self, r.text(1)), dateFormat: try Self.decode(DateFormat.self, r.text(0)),
                           pageTypes: try Self.fromJSON([PageType].self, r.text(2)))
        }.first ?? .default
    }

    public func save(_ profile: JournalProfile) throws {
        try upsert("profile", key: ["id"], [
            "id": 1, "date_format": profile.dateFormat.rawValue, "signifiers": try Self.json(profile.signifiers),
            "page_types": try Self.json(profile.pageTypes),
        ])
    }

    // MARK: Days

    public func days() throws -> [JournalDocument] {
        try db.query("SELECT document FROM days ORDER BY position") { try Self.fromJSON(JournalDocument.self, $0.text(0)) }
    }

    // ponytail: each document is one JSON blob because days are a derived cache rebuilt wholesale; split into columns when something queries inside them.
    public func replaceDays(_ documents: [JournalDocument]) throws {
        try db.transaction { try writeDays(documents) }
    }

    /// Call inside the transaction that changes the records the days are derived from.
    private func writeDays(_ documents: [JournalDocument]) throws {
        try db.run("DELETE FROM days")
        for (i, doc) in documents.enumerated() {
            try db.run("INSERT INTO days (position, id, document) VALUES (?, ?, ?)", [i, doc.id, try Self.json(doc)])
        }
    }

    // MARK: Archive

    /// Writes a consistent copy of the library into `folder`, which must not exist yet:
    /// `journal.sqlite` (a compacted snapshot via `VACUUM INTO`) plus copies of `Images/` and `Crops/`.
    /// The result has the `LibraryLocation` layout, so `SQLiteStore(url:)` can open it. The folder is owner-only (0700).
    // ponytail: a plain folder, not a zip; files are copied after the snapshot, so one imported meanwhile is included but unreferenced.
    public func archive(library: LibraryLocation, to folder: URL) throws {
        let target = LibraryLocation(folder: folder)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        try db.run("VACUUM INTO ?", [target.database.path])
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: target.database.path)
        for (source, copy) in [(library.images, target.images), (library.crops, target.crops)]
        where FileManager.default.fileExists(atPath: source.path) {
            try FileManager.default.copyItem(at: source, to: copy)
        }
    }

    // MARK: Helpers

    /// INSERT, or UPDATE in place on a key conflict. Unlike INSERT OR REPLACE this keeps the rowid (list order)
    /// and never deletes the row, so re-saving a page does not cascade away its children.
    /// `keep`: columns written on insert only.
    private func upsert(_ table: String, key: [String], keep: [String] = [], _ values: KeyValuePairs<String, Any?>) throws {
        let columns = values.map(\.key)
        let updates = columns.filter { !key.contains($0) && !keep.contains($0) }.map { "\($0) = excluded.\($0)" }
        let sql = """
            INSERT INTO \(table) (\(columns.joined(separator: ", "))) VALUES (\(columns.map { _ in "?" }.joined(separator: ", ")))
            ON CONFLICT (\(key.joined(separator: ", "))) DO UPDATE SET \(updates.joined(separator: ", "))
            """
        try db.run(sql, values.map(\.value))
    }

    private static func decode<T: RawRepresentable<String>>(_: T.Type, _ raw: String) throws -> T {
        guard let value = T(rawValue: raw) else { throw SQLiteError(code: 0, message: "Unknown \(T.self) '\(raw)'") }
        return value
    }

    private static func json(_ value: some Encodable) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return String(decoding: try encoder.encode(value), as: UTF8.self)
    }

    private static func fromJSON<T: Decodable>(_: T.Type, _ text: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(text.utf8))
    }
}
