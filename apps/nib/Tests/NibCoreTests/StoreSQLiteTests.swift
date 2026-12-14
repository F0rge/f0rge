import Foundation
@testable import NibCore
import Testing

@Suite struct StoreSQLiteTests {
    @Test func failedDayRefreshRollsBackMovesAndNotebookDeletion() async throws {
        try await withTempDir { dir in
            let url = LibraryLocation(folder: dir).database
            let store = try SQLiteStore(url: url)
            let destination = try await store.createNotebook(name: "Travel")
            let books = try await store.notebooks()
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .reviewed, transcript: "- Park")
            let note = Comment(anchor: .line(page: page.id, line: 0), text: "Friday")
            try await store.save(page)
            try await store.save(note)
            let before = JournalDocument.days(from: [page], profile: .default)
            try await store.replaceDays(before)
            let db = try Database(url: url)
            try db.execute("""
                CREATE TRIGGER reject_refresh AFTER DELETE ON days
                BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;
                """)

            await #expect(throws: SQLiteError.self) {
                _ = try await store.movePage(id: page.id, from: page.notebookID, to: destination.id)
            }
            #expect(try await store.pages() == [page])
            await #expect(throws: SQLiteError.self) {
                _ = try await store.removeFromLibrary(notebookID: page.notebookID, expectedPages: [page.id])
            }
            let reopened = try SQLiteStore(url: url)
            #expect(try await reopened.notebooks() == books)
            #expect(try await reopened.pages() == [page])
            #expect(try await reopened.comments() == [note])
            #expect(try await reopened.days() == before)
        }
    }

    @Test func failedPageReorderRollsBackEarlierWrites() async throws {
        try await withTempDir { dir in
            let url = LibraryLocation(folder: dir).database
            let store = try SQLiteStore(url: url)
            let first = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .reviewed,
                                   transcript: "03/11/2026\n- Walked the beach")
            let second = PageRecord(order: 2, imageFile: "Images/b.jpg", status: .reviewed,
                                    transcript: "- Collected brown shells")
            try await store.save(first)
            try await store.save(second)
            let before = JournalDocument.assemble([first, second].map {
                ReviewedPage(id: $0.id, type: $0.type, page: ParsedPage(parsing: $0.transcript ?? "", profile: .default))
            })
            try await store.replaceDays(before)
            // Fail the second destination after the first page has received its new slot.
            let db = try Database(url: url)
            try db.execute("""
                CREATE TRIGGER reject_second_reorder_destination BEFORE UPDATE OF sort_order ON pages
                WHEN NEW.sort_order = 2 BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;
                """)
            await #expect(throws: SQLiteError.self) {
                try await store.reorderReviewedPages(notebookID: Notebook.defaultID, expected: [first.id, second.id], ordered: [second.id, first.id])
            }
            #expect(try await store.pages() == [first, second])
            #expect(try await store.days() == before)
        }
    }

    @Test func migrationsRunOnceAndDataSurvivesReopen() async throws {
        try await withTempDir { dir in
            let url = LibraryLocation(folder: dir.appending(path: "Nested")).database
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            do {
                let store = try SQLiteStore(url: url)
                #expect(store.appliedMigrations == Schema.latestVersion)
                try await store.save(page)
            }
            let reopened = try SQLiteStore(url: url)
            #expect(reopened.appliedMigrations == 0)
            #expect(!FileManager.default.fileExists(atPath: SQLiteStore.backupURL(for: url).path), "a new library has nothing to back up")
            #expect(try await reopened.pages().map(\.id) == [page.id])

            let db = try Database(url: url)
            #expect(try db.query("PRAGMA user_version") { $0.int(0) } == [Schema.latestVersion])
            #expect(try db.query("PRAGMA journal_mode") { $0.text(0) } == ["wal"])
        }
    }

    @Test func version1UpgradesWithPagesInTheDefaultNotebook() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let ids = [UUID(), UUID()]
            do {
                let v1 = try Database(url: url)
                try v1.execute("PRAGMA foreign_keys = ON;")
                try v1.execute(Schema.migrations[0])
                try v1.execute("PRAGMA user_version = 1")
                for (i, id) in ids.enumerated() {
                    try v1.run("INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at) VALUES (?, ?, ?, 'daily', 'reviewed', ?, ?)",
                               [id, i + 1, "Images/\(i).jpg", "· Mend the net \(i)", Date(timeIntervalSinceReferenceDate: 800_000_000)])
                }
                try v1.run("INSERT INTO line_edits (id, page_id, line, before, after, timestamp) VALUES (?, ?, 0, 'a', 'b', 0)", [UUID(), ids[0]])
            }
            let stale = dir.appending(path: "journal.sqlite.before-v1")
            try Data("older backup".utf8).write(to: stale)

            let store = try SQLiteStore(url: url)
            #expect(store.appliedMigrations == Schema.latestVersion - 1)

            let backup = SQLiteStore.backupURL(for: url)
            #expect(backup.lastPathComponent == "journal.sqlite.before-v\(Schema.latestVersion)")
            let copy = try Database(url: backup)
            #expect(try copy.query("PRAGMA user_version") { $0.int(0) } == [1], "the copy is the database before migrating")
            #expect(try copy.query("SELECT id FROM pages ORDER BY sort_order") { try $0.uuid(0) } == ids)
            #expect(try permissions(backup) == 0o600)
            #expect(!FileManager.default.fileExists(atPath: stale.path), "only the latest backup is kept")
            _ = try SQLiteStore(url: url)
            #expect(try FileManager.default.contentsOfDirectory(atPath: dir.path).filter { $0.contains(".before-v") } == [backup.lastPathComponent])
            let pages = try await store.pages()
            #expect(pages.map(\.id) == ids)
            #expect(pages.map(\.transcript) == ["· Mend the net 0", "· Mend the net 1"])
            #expect(pages.allSatisfy { $0.notebookID == Notebook.defaultID })
            #expect(try await store.notebooks() == [Notebook(id: Notebook.defaultID, name: "Notebook 1")])
            #expect(try await store.lineEdits(for: ids[0]).count == 1, "children survive the upgrade")
            #expect(try await store.dismissedSuggestions().isEmpty)
        }
    }

    @Test func version2UpgradesWithPagesThatHaveNoOrigin() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let id = UUID(), notebook = UUID()
            do {
                let v2 = try Database(url: url)
                try v2.execute("PRAGMA foreign_keys = ON;")
                try v2.execute(Schema.migrations[0])
                try v2.execute(Schema.migrations[1])
                try v2.execute("PRAGMA user_version = 2")
                try v2.run("INSERT INTO notebooks (id, name, created_order) VALUES (?, 'Travel', 1)", [notebook])
                try v2.run("""
                    INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at, notebook_id)
                    VALUES (?, 4, 'Images/a.jpg', 'daily', 'toReview', NULL, ?, ?)
                    """, [id, Date(timeIntervalSinceReferenceDate: 800_000_000), notebook])
                try v2.run("INSERT INTO reader_outputs (page_id, role, reader_name, text, created_at) VALUES (?, 'main', 'A', 't', 0)", [id])
            }

            let store = try SQLiteStore(url: url)
            #expect(store.appliedMigrations == Schema.latestVersion - 2)
            let copy = try Database(url: SQLiteStore.backupURL(for: url))
            #expect(try copy.query("PRAGMA user_version") { $0.int(0) } == [2], "backed up before migrating")
            #expect(try copy.query("SELECT id FROM pages") { try $0.uuid(0) } == [id])

            let expected = PageRecord(id: id, notebookID: notebook, order: 4, imageFile: "Images/a.jpg", status: .toReview,
                                      importedAt: Date(timeIntervalSinceReferenceDate: 800_000_000))
            #expect(try await store.pages() == [expected], "no source photo, no turns, no split")
            #expect(try await store.readerOutputs(for: id).count == 1, "children survive the upgrade")

            var split = expected
            (split.sourceImage, split.quarterTurns, split.splitFraction, split.side) = ("Images/spread.jpg", 2, 0.5, 0)
            try await store.save(split)
            #expect(try await SQLiteStore(url: url).pages() == [split])
        }
    }

    @Test func version3UpgradesWithEveryWordBoxCleared() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let id = UUID()
            do {
                let v3 = try Database(url: url)
                try v3.execute("PRAGMA foreign_keys = ON;")
                for m in Schema.migrations[0..<3] { try v3.execute(m) }
                try v3.execute("PRAGMA user_version = 3")
                try v3.run("""
                    INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at, notebook_id)
                    VALUES (?, 1, 'Images/a.jpg', 'daily', 'toReview', NULL, 0, '00000000-0000-0000-0000-000000000001')
                    """, [id])
                // A guessed word box from older code, and a line box stored as a newline row by an unreleased build.
                try v3.run("INSERT INTO word_boxes (page_id, position, text, line, x, y, width, height) VALUES (?, 0, 'Mend', 0, 0.1, 0.1, 0.1, 0.05)", [id])
                try v3.run("INSERT INTO word_boxes (page_id, position, text, line, x, y, width, height) VALUES (?, 1, ?, 0, 0, 0.1, 1, 0.05)", [id, "\n"])
            }

            let store = try SQLiteStore(url: url)
            #expect(store.appliedMigrations == Schema.latestVersion - 3)
            let copy = try Database(url: SQLiteStore.backupURL(for: url))
            #expect(try copy.query("PRAGMA user_version") { $0.int(0) } == [3], "backed up before migrating")
            #expect(try copy.query("SELECT count(*) FROM word_boxes") { $0.int(0) } == [2], "the backup keeps the old boxes")

            #expect(try await store.pages().map(\.id) == [id])
            #expect(try await store.wordBoxes(for: id).isEmpty, "no guessed box survives")
            #expect(try await store.lineBoxes(for: id).isEmpty, "so the page counts as never boxed by the model")
            let line = NormalizedRect(x: 0, y: 0.1, width: 1, height: 0.05)
            try await store.saveLineBoxes([0: line], for: id)
            #expect(try await SQLiteStore(url: url).lineBoxes(for: id) == [0: line])
        }
    }

    @Test func version4UpgradesUnchangedWithABackupSoAnOlderBuildRefusesIt() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let page = UUID(), correction = UUID()
            do {
                let v4 = try Database(url: url)
                try v4.execute("PRAGMA foreign_keys = ON;")
                for m in Schema.migrations[0..<4] { try v4.execute(m) }
                try v4.execute("PRAGMA user_version = 4")
                try v4.run("""
                    INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at, notebook_id)
                    VALUES (?, 1, 'Images/a.jpg', 'daily', 'toReview', NULL, 0, '00000000-0000-0000-0000-000000000001')
                    """, [page])
                try v4.run("""
                    INSERT INTO corrections (id, page_id, line, token_start, token_end, main_reading, final, resolution, timestamp)
                    VALUES (?, ?, 0, 0, 1, 'Mira', 'Mara', 'typed', 0)
                    """, [correction, page])
            }

            let store = try SQLiteStore(url: url)
            #expect(store.appliedMigrations == Schema.latestVersion - 4)
            let copy = try Database(url: SQLiteStore.backupURL(for: url))
            #expect(SQLiteStore.backupURL(for: url).lastPathComponent == "journal.sqlite.before-v\(Schema.latestVersion)")
            #expect(try copy.query("PRAGMA user_version") { $0.int(0) } == [4], "backed up before the new resolutions can be written")
            #expect(try await store.corrections().map(\.id) == [correction], "nothing else changes")
            // New resolutions are only ever written to a version-5 or later library, which a version-4 build refuses as newer.
            try await store.save(CorrectionRecord(pageID: page, line: 1, tokens: 0..<1, mainReading: "lark", final: "[?]", resolution: .unreadable))
            #expect(try Database(url: url).query("PRAGMA user_version") { $0.int(0) } == [Schema.latestVersion])
        }
    }

    @Test func version5AssignsEachDayNoteOnceByReviewedHeading() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let older = UUID(), newer = UUID(), page = UUID()
            let ids = (0..<4).map { _ in UUID() }
            do {
                let v5 = try Database(url: url)
                for migration in Schema.migrations.prefix(5) { try v5.execute(migration) }
                try v5.execute("""
                    PRAGMA user_version = 5;
                    INSERT INTO profile VALUES (1, 'YYYY-MM-DD', '[]', '[]');
                    """)
                try v5.run("INSERT INTO notebooks VALUES (?, 'Travel', 1), (?, 'Pocket', 2)", [older, newer])
                // Same date in two notebooks, with the newer notebook first in page order. Leave the days cache empty.
                try v5.run("""
                    INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at, notebook_id) VALUES
                    (?, 1, 'Images/a.jpg', 'daily', 'reviewed', ?, 0, ?),
                    (?, 2, 'Images/b.jpg', 'daily', 'reviewed', '2026-11-02', 0, ?),
                    (?, 3, 'Images/c.jpg', 'daily', 'toReview', '2026-11-01', 0, ?)
                    """, [page, "2026-11-01\n- Walk\n2026-11-02", newer, UUID(), older, UUID(), Notebook.defaultID])
                for day in 1...3 {
                    try v5.run("""
                        INSERT INTO comments (id, day_year, day_month, day_day, text, created_at)
                        VALUES (?, 2026, 11, ?, 'Note', 123)
                        """, [ids[day - 1], day])
                }
                try v5.run("INSERT INTO comments (id, page_id, line, text, created_at) VALUES (?, ?, 1, 'Line', 123)", [ids[3], page])
            }
            let store = try SQLiteStore(url: url)
            #expect(store.appliedMigrations == Schema.latestVersion - 5)
            let backup = try Database(url: SQLiteStore.backupURL(for: url))
            #expect(try Schema.version(backup) == 5)
            #expect(try backup.query("SELECT id FROM comments ORDER BY rowid") { try $0.uuid(0) } == ids)
            let at = Date(timeIntervalSinceReferenceDate: 123)
            var expected = [newer, older, Notebook.defaultID].enumerated().map { index, owner in
                let date = JournalDate(year: 2026, month: 11, day: index + 1)
                return Comment(id: ids[index], anchor: .day(date, notebookID: owner), text: "Note", createdAt: at)
            }
            expected.append(Comment(id: ids[3], anchor: .line(page: page, line: 1), text: "Line", createdAt: at))
            #expect(try await store.comments() == expected)
            #expect(try await SQLiteStore(url: url).comments() == expected)
        }
    }

    @Test func version5MayHaveDeletedTheOriginalNotebook() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let owner = UUID(), id = UUID()
            do {
                let v5 = try Database(url: url)
                for migration in Schema.migrations.prefix(5) { try v5.execute(migration) }
                try v5.execute("PRAGMA user_version = 5; DELETE FROM notebooks;")
                try v5.run("INSERT INTO notebooks VALUES (?, 'Travel', 1)", [owner])
                try v5.run("INSERT INTO comments (id, day_year, day_month, day_day, text, created_at) VALUES (?, 2026, 11, 3, 'Note', 123)", [id])
            }
            let store = try SQLiteStore(url: url)
            #expect(try await store.comments().first?.anchor == .day(JournalDate(year: 2026, month: 11, day: 3), notebookID: owner))
        }
    }

    @Test func version6UpgradesWithEveryPageAsShot() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let id = UUID()
            do {
                let v6 = try Database(url: url)
                for migration in Schema.migrations.prefix(6) { try v6.execute(migration) }
                try v6.execute("PRAGMA user_version = 6")
                try v6.run("""
                    INSERT INTO pages (id, sort_order, image_file, type, status, transcript, imported_at, notebook_id, quarter_turns)
                    VALUES (?, 1, 'Images/a.jpg', 'daily', 'toReview', NULL, 0, '00000000-0000-0000-0000-000000000001', 1)
                    """, [id])
            }

            let store = try SQLiteStore(url: url)
            #expect(Schema.latestVersion == 7)
            #expect(store.appliedMigrations == 1)
            #expect(try Schema.version(Database(url: SQLiteStore.backupURL(for: url))) == 6, "backed up before migrating")
            var page = PageRecord(id: id, order: 1, imageFile: "Images/a.jpg", status: .toReview,
                                  importedAt: Date(timeIntervalSinceReferenceDate: 0), quarterTurns: 1)
            #expect(try await store.pages() == [page], "an existing page has no prep")

            page.prep = PagePrep(file: "Images/a-prep.jpg", steps: [PrepStep(.rotate(quarterTurns: 1))], outcome: .retake("Blurred"))
            try await store.save(page)
            #expect(try await SQLiteStore(url: url).pages() == [page])
        }
    }

    /// Fail closed, as an unknown enum value does: dropping the prep would show boxes found on the prepared image over
    /// the page crop, and the next save would erase it.
    @Test func undecodablePrepFailsThePageListAndInvalidJSONIsRefused() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let store = try SQLiteStore(url: url)
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg")
            try await store.save(page)
            let db = try Database(url: url)
            // As a newer build with a tool this one lacks would write it.
            let newer = #"{"file":"Images/a-prep.jpg","steps":[{"tool":{"flattenCurve":{"_0":0.5}}}]}"#
            try db.run("UPDATE pages SET prep = ? WHERE id = ?", [newer, page.id])
            await #expect(throws: DecodingError.self) { try await store.pages() }

            #expect(throws: SQLiteError.self) { try db.run("UPDATE pages SET prep = 'not json' WHERE id = ?", [page.id]) }
            #expect(try db.query("SELECT prep FROM pages") { $0.text(0) } == [newer])
        }
    }

    @Test func deletedTranscriptsLeaveNoTraceInTheFile() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            let marker = "Synthetic secret about the harbour \(UUID().uuidString)"
            // Long enough to spill into overflow pages, which macOS's default (secure_delete = FAST) leaves on the freelist unzeroed.
            let long = String(repeating: "- Tide was low and cold\n", count: 800) + marker
            let page = PageRecord(order: 1, imageFile: "Images/a.jpg", status: .reviewed, transcript: long)
            let kept = PageRecord(order: 2, imageFile: "Images/b.jpg", transcript: "· Mend the net")
            do {
                let store = try SQLiteStore(url: url)
                try await store.save(page)
                try await store.save(kept)
            } // closing checkpoints the WAL into the file
            #expect(try Data(contentsOf: url).range(of: Data(marker.utf8)) != nil, "the check can see the text")
            do { try await SQLiteStore(url: url).deletePage(id: page.id) }
            #expect(try Data(contentsOf: url).range(of: Data(marker.utf8)) == nil)
            #expect(try await SQLiteStore(url: url).pages() == [kept])
        }
    }

    @Test func libraryFolderAndDatabaseAreOwnerOnly() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Nib"))
            let store = try SQLiteStore(url: library.database)
            try await store.save(PageRecord(order: 1, imageFile: "Images/a.jpg"))
            #expect(try permissions(library.folder) == 0o700)
            for file in [library.database.path, library.database.path + "-wal", library.database.path + "-shm"] {
                #expect(try permissions(URL(filePath: file)) == 0o600, "\(file)")
            }

            let older = dir.appending(path: "Older").appending(path: "journal.sqlite")
            try FileManager.default.createDirectory(at: older.deletingLastPathComponent(), withIntermediateDirectories: true)
            FileManager.default.createFile(atPath: older.path, contents: nil, attributes: [.posixPermissions: 0o644])
            _ = try SQLiteStore(url: older)
            #expect(try permissions(older) == 0o600, "an existing world-readable database is tightened")

            let photosFirst = LibraryLocation(folder: dir.appending(path: "Fresh"))
            let images = ImageLibrary(location: photosFirst)
            _ = try images.importCrop(pngData: Data("synthetic crop".utf8))
            let photo = dir.appending(path: "page.jpg")
            try Data("synthetic page".utf8).write(to: photo)
            _ = try images.importFile(photo)
            for folder in [photosFirst.folder, photosFirst.crops, photosFirst.images] { #expect(try permissions(folder) == 0o700, "\(folder.path)") }
        }
    }

    @Test func refusesANewerSchema() async throws {
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            try Database(url: url).execute("PRAGMA user_version = \(Schema.latestVersion + 1)")
            #expect(throws: SQLiteError.newerSchema) { try SQLiteStore(url: url) }
            #expect(SQLiteError.newerSchema.localizedDescription == "This library was created by a newer version of Nib.")
        }
    }

    @Test func errorsReadAsSentences() async throws {
        #expect(SQLiteError.foreignKey.localizedDescription == "The page or notebook this belongs to no longer exists.")
        #expect(SQLiteError(code: 5, message: "database is locked").localizedDescription.contains("in use"))
        #expect(SQLiteError(code: 266, message: "disk I/O error").localizedDescription.contains("disk"), "extended code SQLITE_IOERR_READ")
        try await withTempDir { dir in
            let url = dir.appending(path: "journal.sqlite")
            try Data(repeating: 0x5A, count: 4096).write(to: url)
            #expect(throws: SQLiteError.self) { try SQLiteStore(url: url) }
            do { _ = try SQLiteStore(url: url) } catch {
                #expect(error.localizedDescription == "The library file is damaged or is not a Nib library.")
            }
        }
    }

    @Test func imageLibraryCopiesByteForByte() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Nib"))
            let images = ImageLibrary(location: library)
            let original = dir.appending(path: "IMG_0001.HEIC")
            let bytes = Data((0..<4096).map { UInt8($0 % 251) })
            try bytes.write(to: original)

            let name = try images.importFile(original)
            #expect(name.hasPrefix("Images/") && name.hasSuffix(".heic"))
            #expect(try Data(contentsOf: images.url(for: name)) == bytes)
            #expect(try Data(contentsOf: original) == bytes)
            #expect(try library.sizeOnDisk() >= bytes.count)

            try images.delete(name)
            #expect(!FileManager.default.fileExists(atPath: try images.url(for: name).path))
            try images.delete(name) // already gone
            #expect(throws: CocoaError.self) { try images.url(for: "Images/../journal.sqlite") }
        }
    }

    @Test func imageDeletionStaysInsideImagesAndNeverRecurses() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Nib"))
            let images = ImageLibrary(location: library)
            let fm = FileManager.default
            let nested = library.images.appending(path: "nested")
            let outside = dir.appending(path: "outside.jpg")
            let bytes = Data("synthetic photo".utf8)
            try bytes.write(to: outside)
            try images.delete("Images/missing.jpg")
            try fm.createDirectory(at: nested, withIntermediateDirectories: true)
            try bytes.write(to: nested.appending(path: "kept.jpg"))
            #expect(throws: POSIXError.self) { try images.delete("Images/nested") }
            #expect(throws: CocoaError.self) { try images.delete("Images/nested/kept.jpg") }
            #expect(throws: CocoaError.self) { try images.delete("Images/../../outside.jpg") }
            #expect(try Data(contentsOf: nested.appending(path: "kept.jpg")) == bytes)

            try fm.createSymbolicLink(at: library.images.appending(path: "link.jpg"), withDestinationURL: outside)
            try images.delete("Images/link.jpg")
            try fm.moveItem(at: library.images, to: library.folder.appending(path: "saved"))
            try fm.createSymbolicLink(at: library.images, withDestinationURL: dir)
            #expect(throws: POSIXError.self) { try images.delete("Images/outside.jpg") }
            #expect(try Data(contentsOf: outside) == bytes)
        }
    }

    /// Foundation drops `/private` only from paths that exist, so an existing `Images/` and a new file under it once disagreed.
    @Test func imageLibraryWorksUnderPrivateAndSymlinkedFolders() throws {
        let fm = FileManager.default
        let real = URL(filePath: "/private/tmp/nib-tests-\(UUID().uuidString)", directoryHint: .isDirectory)
        let link = URL(filePath: "/tmp/nib-tests-link-\(UUID().uuidString)")
        try fm.createDirectory(at: real, withIntermediateDirectories: true)
        try fm.createSymbolicLink(at: link, withDestinationURL: real)
        defer { try? fm.removeItem(at: link); try? fm.removeItem(at: real) }
        let photo = real.appending(path: "page.jpg")
        try Data("synthetic page".utf8).write(to: photo)

        for folder in [real, link] {
            let images = ImageLibrary(location: LibraryLocation(folder: folder.appending(path: "Nib-\(folder == real ? "real" : "link")")))
            for _ in 0..<2 { // the second import runs with Images/ already present
                let name = try images.importFile(photo)
                #expect(try Data(contentsOf: images.url(for: name)) == Data("synthetic page".utf8), "\(folder.path)")
            }
            let crop = try images.importCrop(pngData: Data("synthetic crop".utf8))
            #expect(try Data(contentsOf: images.cropURL(for: crop)) == Data("synthetic crop".utf8))
            #expect(throws: CocoaError.self) { try images.url(for: "Images/../journal.sqlite") }
            #expect(throws: CocoaError.self) { try images.url(for: "Images") }
            #expect(throws: CocoaError.self) { try images.cropURL(for: "../Images/a.jpg") }
        }
    }

    @Test func cropsAreSavedUnderCropsAndStayInside() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Nib"))
            let images = ImageLibrary(location: library)
            let png = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3])

            let id = try images.importCrop(pngData: png)
            #expect(id.hasSuffix(".png") && !id.contains("/"))
            let url = try images.cropURL(for: id)
            #expect(url.deletingLastPathComponent().standardizedFileURL == library.crops.standardizedFileURL)
            #expect(try Data(contentsOf: url) == png)
            for escape in ["../journal.sqlite", "../Images/a.jpg", "a/../../../x.png", ""] {
                #expect(throws: CocoaError.self) { try images.cropURL(for: escape) }
            }
        }
    }

    @Test func archiveIsAnOpenableLibrary() async throws {
        try await withTempDir { dir in
            let library = LibraryLocation(folder: dir.appending(path: "Nib"))
            let store = try SQLiteStore(url: library.database)
            let photo = dir.appending(path: "page.jpg")
            try Data("synthetic page".utf8).write(to: photo)
            let name = try ImageLibrary(location: library).importFile(photo)
            let crop = try ImageLibrary(location: library).importCrop(pngData: Data("synthetic crop".utf8))
            let page = PageRecord(order: 1, imageFile: name, status: .reviewed, transcript: "· Mend the net")
            try await store.save(page)
            try await store.saveWordBoxes([WordBox(text: "Mend", rect: NormalizedRect(x: 0.1, y: 0.1, width: 0.1, height: 0.05), line: 0)], for: page.id)

            let archive = dir.appending(path: "Journal Archive")
            try await store.archive(library: library, to: archive)
            #expect(try permissions(archive) == 0o700)
            #expect(try permissions(LibraryLocation(folder: archive).database) == 0o600)

            let copy = try SQLiteStore(url: LibraryLocation(folder: archive).database)
            #expect(try await copy.pages() == [page])
            #expect(try await copy.wordBoxes(for: page.id).count == 1)
            let copied = ImageLibrary(location: LibraryLocation(folder: archive))
            #expect(try Data(contentsOf: copied.url(for: name)) == Data("synthetic page".utf8))
            #expect(try Data(contentsOf: copied.cropURL(for: crop)) == Data("synthetic crop".utf8))
            await #expect(throws: (any Error).self) { try await store.archive(library: library, to: archive) }
        }
    }
}

/// The permission bits of a file or folder.
private func permissions(_ url: URL) throws -> Int {
    (try FileManager.default.attributesOfItem(atPath: url.path)[.posixPermissions] as? Int ?? -1) & 0o777
}
