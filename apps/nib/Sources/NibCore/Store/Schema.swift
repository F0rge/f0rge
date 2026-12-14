import Foundation

/// Migrations in order: `migrations[n]` takes `PRAGMA user_version` from n to n + 1.
/// Append only; never edit a shipped migration.
/// Dates are REAL seconds since 2001-01-01 UTC; ids are uppercase UUID text.
enum Schema {
    static let migrations: [String] = [
        """
        CREATE TABLE pages (
            id TEXT PRIMARY KEY,
            sort_order INTEGER NOT NULL,
            image_file TEXT NOT NULL,
            type TEXT NOT NULL,
            status TEXT NOT NULL,
            transcript TEXT,
            imported_at REAL NOT NULL
        );
        CREATE INDEX pages_sort_order ON pages (sort_order);

        CREATE TABLE reader_outputs (
            page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
            role TEXT NOT NULL,
            reader_name TEXT NOT NULL,
            text TEXT NOT NULL,
            created_at REAL NOT NULL,
            PRIMARY KEY (page_id, role)
        );

        CREATE TABLE corrections (
            id TEXT PRIMARY KEY,
            page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
            line INTEGER NOT NULL,
            token_start INTEGER NOT NULL,
            token_end INTEGER NOT NULL,
            main_reading TEXT NOT NULL,
            second_reading TEXT,
            final TEXT NOT NULL,
            resolution TEXT NOT NULL,
            box_x REAL, box_y REAL, box_width REAL, box_height REAL,
            timestamp REAL NOT NULL
        );
        CREATE INDEX corrections_page ON corrections (page_id);

        CREATE TABLE line_edits (
            id TEXT PRIMARY KEY,
            page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
            line INTEGER NOT NULL,
            before TEXT NOT NULL,
            after TEXT NOT NULL,
            timestamp REAL NOT NULL
        );
        CREATE INDEX line_edits_page ON line_edits (page_id);

        CREATE TABLE word_boxes (
            page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            text TEXT NOT NULL,
            line INTEGER NOT NULL,
            x REAL NOT NULL, y REAL NOT NULL, width REAL NOT NULL, height REAL NOT NULL,
            PRIMARY KEY (page_id, position)
        );

        -- Anchored to a page line or a day (the day may be invalid, e.g. month 17, until reviewed).
        CREATE TABLE comments (
            id TEXT PRIMARY KEY,
            page_id TEXT REFERENCES pages (id) ON DELETE CASCADE,
            line INTEGER,
            day_year INTEGER, day_month INTEGER, day_day INTEGER,
            text TEXT NOT NULL,
            created_at REAL NOT NULL,
            CHECK ((page_id IS NOT NULL AND line IS NOT NULL AND day_year IS NULL)
                OR (page_id IS NULL AND line IS NULL AND day_year IS NOT NULL AND day_month IS NOT NULL AND day_day IS NOT NULL))
        );
        CREATE INDEX comments_page ON comments (page_id);

        CREATE TABLE glossary_entries (
            id TEXT PRIMARY KEY,
            term TEXT NOT NULL,
            kind TEXT NOT NULL,
            misreads TEXT NOT NULL CHECK (json_valid(misreads)),
            mode TEXT NOT NULL,
            note TEXT
        );

        -- One row; absent until the profile is first saved.
        CREATE TABLE profile (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            date_format TEXT NOT NULL,
            signifiers TEXT NOT NULL CHECK (json_valid(signifiers)),
            page_types TEXT NOT NULL CHECK (json_valid(page_types))
        );

        -- Derived from reviewed pages and replaced wholesale by replaceDays.
        CREATE TABLE days (
            position INTEGER PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            document TEXT NOT NULL CHECK (json_valid(document))
        );
        """,
        // 2: notebooks, with existing pages in "Notebook 1" (Notebook.defaultID); dismissed glossary suggestions.
        """
        CREATE TABLE notebooks (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_order INTEGER NOT NULL UNIQUE
        );
        INSERT INTO notebooks (id, name, created_order) VALUES ('00000000-0000-0000-0000-000000000001', 'Notebook 1', 0);

        -- Nullable only because SQLite cannot add a REFERENCES column with a non-null default; the store always writes it.
        ALTER TABLE pages ADD COLUMN notebook_id TEXT REFERENCES notebooks (id);
        UPDATE pages SET notebook_id = '00000000-0000-0000-0000-000000000001';
        CREATE INDEX pages_notebook ON pages (notebook_id);

        CREATE TABLE dismissed_suggestions (
            term TEXT NOT NULL,
            misreads_key TEXT NOT NULL,
            PRIMARY KEY (term, misreads_key)
        );
        """,
        // 3: where each page came from. Existing pages get no source photo, no rotation and no split.
        """
        ALTER TABLE pages ADD COLUMN source_image TEXT;
        ALTER TABLE pages ADD COLUMN quarter_turns INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE pages ADD COLUMN split_fraction REAL;
        ALTER TABLE pages ADD COLUMN side INTEGER;
        """,
        // 4: each transcript line's box from the grounding model, in its own table. A page with no line boxes was never
        // boxed by the model. Every word box stored before this was placed by older code (Vision, the ink or a guess),
        // so all of them are deleted: those pages have no line boxes either, and the app boxes them again once.
        """
        CREATE TABLE line_boxes (
            page_id TEXT NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
            line INTEGER NOT NULL,
            x REAL NOT NULL, y REAL NOT NULL, width REAL NOT NULL, height REAL NOT NULL,
            PRIMARY KEY (page_id, line)
        );
        DELETE FROM word_boxes;
        """,
        // 5: no table changes. Corrections may now hold the resolutions `typedUnflagged` and `unreadable`, which a
        // version-4 build cannot read: the bump makes it refuse the library as newer instead of failing on a row, and
        // takes the automatic `.before-v5` copy first.
        """
        SELECT 1;
        """,
        // 6: keep the original notebook ID even after deletion. Day notes outlive notebooks, so unlike
        // line notes they validate their owner on save instead of referencing a row that can disappear.
        """
        CREATE TABLE scoped_comments (
            id TEXT PRIMARY KEY,
            page_id TEXT REFERENCES pages (id) ON DELETE CASCADE,
            line INTEGER,
            notebook_id TEXT,
            day_year INTEGER, day_month INTEGER, day_day INTEGER,
            text TEXT NOT NULL,
            created_at REAL NOT NULL,
            CHECK ((page_id IS NOT NULL AND line IS NOT NULL AND notebook_id IS NULL AND day_year IS NULL)
                OR (page_id IS NULL AND line IS NULL AND notebook_id IS NOT NULL
                    AND day_year IS NOT NULL AND day_month IS NOT NULL AND day_day IS NOT NULL))
        );
        INSERT INTO scoped_comments (id, page_id, line, notebook_id, day_year, day_month, day_day, text, created_at)
        SELECT id, page_id, line, CASE WHEN page_id IS NULL THEN
                   (SELECT id FROM notebooks ORDER BY created_order LIMIT 1) END,
               day_year, day_month, day_day, text, created_at
        FROM comments ORDER BY rowid;
        DROP TABLE comments;
        ALTER TABLE scoped_comments RENAME TO comments;
        CREATE INDEX comments_page ON comments (page_id);
        """,
        // 7: how each page's photo was prepared (`PagePrep` as JSON); NULL, as for every existing page, means the page
        // crop as shot. A row that fails to decode fails `pages()`, as an unknown enum value does elsewhere, so a build
        // that changes PagePrep's shape or adds a PrepTool or PrepOutcome case must bump the version again (as 5 did).
        """
        ALTER TABLE pages ADD COLUMN prep TEXT CHECK (json_valid(prep));
        """,
    ]

    static var latestVersion: Int { migrations.count }

    static func version(_ db: Database) throws -> Int {
        try db.query("PRAGMA user_version") { $0.int(0) }.first ?? 0
    }

    /// v5 stored only a date. Use reviewed headings because the days cache can be stale. If the date occurs in
    /// several notebooks, keep the note once in the oldest matching notebook. Unmatched dates stay in the oldest remaining notebook.
    private static func assignDayNotes(_ db: Database) throws {
        let notes = try db.query("SELECT id, day_year, day_month, day_day FROM comments WHERE page_id IS NULL") { row in
            (try row.uuid(0), JournalDate(year: row.int(1), month: row.int(2), day: row.int(3)))
        }
        guard !notes.isEmpty else { return }
        let profile = try SQLiteStore.readProfile(db)
        var owners: [JournalDate: UUID] = [:]
        _ = try db.query("""
            SELECT p.notebook_id, p.transcript FROM pages p JOIN notebooks n ON p.notebook_id = n.id
            WHERE p.status = 'reviewed' AND p.type = 'daily' ORDER BY n.created_order
            """) { row in
            let notebook = try row.uuid(0)
            for line in ParsedPage(parsing: row.text(1), profile: profile).lines {
                if let date = line.date, owners[date] == nil { owners[date] = notebook }
            }
        }
        for (id, date) in notes {
            if let notebook = owners[date] {
                try db.run("UPDATE comments SET notebook_id = ? WHERE id = ?", [notebook, id])
            }
        }
    }

    /// Applies pending migrations, each in its own transaction. Returns how many ran.
    static func migrate(_ db: Database) throws -> Int {
        let current = try version(db)
        guard current <= latestVersion else {
            throw SQLiteError.newerSchema
        }
        for version in current..<latestVersion {
            try db.transaction {
                try db.execute(migrations[version])
                if version == 5 { try assignDayNotes(db) }
                try db.execute("PRAGMA user_version = \(version + 1)")
            }
        }
        return latestVersion - current
    }
}
