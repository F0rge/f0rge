import Foundation

/// A page whose transcript has been reviewed, in journal order.
public struct ReviewedPage: Sendable, Hashable {
    public var id: PageID
    public var type: PageType
    public var page: ParsedPage
    /// Days run within a notebook; nil counts as one notebook.
    public var notebookID: UUID?

    public init(id: PageID, type: PageType, page: ParsedPage, notebookID: UUID? = nil) {
        self.id = id
        self.type = type
        self.page = page
        self.notebookID = notebookID
    }
}

/// A paragraph: one entry with its continuation lines joined.
public struct Entry: Sendable, Hashable, Codable {
    public var modifiers: [String]
    public var signifier: String?
    public var text: String
    /// Where the entry starts: its page and line index there, for placing line comments on the right day.
    /// Continuation lines that follow belong to the same entry. Nil in documents saved before these existed.
    public var pageID: PageID?
    public var line: Int?

    public init(modifiers: [String] = [], signifier: String? = nil, text: String, pageID: PageID? = nil, line: Int? = nil) {
        self.modifiers = modifiers
        self.signifier = signifier
        self.text = text
        self.pageID = pageID
        self.line = line
    }

    public var rendered: String {
        (modifiers + [signifier].compactMap { $0 } + [text]).filter { !$0.isEmpty }.joined(separator: " ")
    }
}

/// One note: a journal day, a monthly review page or an undated page.
public struct JournalDocument: Sendable, Hashable, Codable, Identifiable {
    public enum Kind: Sendable, Hashable, Codable {
        case day(JournalDate)
        case monthlyReview
        /// An undated page, or daily lines written before the first heading.
        case undated
    }

    /// Stable across re-assembly: the first page and line the document starts at.
    public var id: String
    public var kind: Kind
    public var pageIDs: [PageID]
    public var entries: [Entry]

    public init(id: String, kind: Kind, pageIDs: [PageID], entries: [Entry]) {
        self.id = id
        self.kind = kind
        self.pageIDs = pageIDs
        self.entries = entries
    }

    /// The page and line the document starts at, read from `id`. Nil if `id` is not in that form.
    public var start: (page: PageID, line: Int)? {
        let parts = id.split(separator: ":")
        guard parts.count == 2, let page = UUID(uuidString: String(parts[0])), let line = Int(parts[1]) else { return nil }
        return (page, line)
    }

    /// Words and marks nobody could read (`[?]` words, `¿` marks), for the Days filter.
    public var unreadableCount: Int {
        entries.reduce(0) { n, e in
            n + e.text.split(separator: " ").count { $0 == Token.unreadable }
                + (e.modifiers + [e.signifier].compactMap { $0 }).count { $0 == JournalProfile.unknownSymbol }
        }
    }

    /// The entry a page line belongs to: the last entry starting at or before it in reading order (pages in
    /// `pageIDs` order), so a continuation at the top of a page belongs to the entry it continues. Nil before the
    /// first entry (the day's heading) or for a page outside the document.
    public func entryIndex(page: PageID, line: Int) -> Int? {
        guard let pageIndex = pageIDs.firstIndex(of: page) else { return nil }
        return entries.indices.last { i in
            guard let p = entries[i].pageID.flatMap(pageIDs.firstIndex(of:)), let l = entries[i].line else { return false }
            return p < pageIndex || (p == pageIndex && l <= line)
        }
    }

    /// Paragraphs, one per entry, signifiers kept.
    public var text: String { entries.map(\.rendered).joined(separator: "\n") }

    /// Cuts days at date headings across page boundaries; a repeated heading for a day continues that day's
    /// document, even when other days came in between (a back-filled day). Monthly-review and undated pages
    /// each become their own document.
    // ponytail: no de-hyphenation when a word is split across lines; joined with a space.
    /// Days run within a notebook: a page continues its own notebook's latest day, so notebooks interleaved in page
    /// order (after a reorder) never share a day.
    public static func assemble(_ pages: [ReviewedPage]) -> [JournalDocument] {
        var docs: [JournalDocument] = []
        var owner: [UUID?] = []
        var running: [UUID?: Int] = [:]

        func add(_ line: ParsedLine, at index: Int, to d: Int, page: PageID) {
            if !docs[d].pageIDs.contains(page) { docs[d].pageIDs.append(page) }
            if line.kind == .continuation, !docs[d].entries.isEmpty {
                docs[d].entries[docs[d].entries.count - 1].text += line.text.isEmpty ? "" : " " + line.text
            } else {
                docs[d].entries.append(Entry(modifiers: line.modifiers, signifier: line.signifier, text: line.text, pageID: page, line: index))
            }
        }

        func open(_ doc: JournalDocument, in notebook: UUID?) -> Int {
            docs.append(doc)
            owner.append(notebook)
            return docs.count - 1
        }

        for p in pages {
            let nb = p.notebookID
            guard p.type == .daily else {
                let d = open(JournalDocument(id: "\(p.id.uuidString):0", kind: p.type == .monthlyReview ? .monthlyReview : .undated,
                                             pageIDs: [p.id], entries: []), in: nb)
                for (i, line) in p.page.lines.enumerated() { add(line, at: i, to: d, page: p.id) }
                continue
            }
            for (i, line) in p.page.lines.enumerated() {
                if line.kind == .heading, let date = line.date {
                    if let d = docs.indices.last(where: { docs[$0].kind == .day(date) && owner[$0] == nb }) {
                        if !docs[d].pageIDs.contains(p.id) { docs[d].pageIDs.append(p.id) }
                        running[nb] = d
                    } else {
                        running[nb] = open(JournalDocument(id: "\(p.id.uuidString):\(i)", kind: .day(date), pageIDs: [p.id], entries: []), in: nb)
                    }
                    continue
                }
                let d = running[nb] ?? open(JournalDocument(id: "\(p.id.uuidString):\(i)", kind: .undated, pageIDs: [p.id], entries: []), in: nb)
                running[nb] = d
                add(line, at: i, to: d, page: p.id)
            }
        }
        return docs
    }

    /// The days of the reviewed pages, in page order, each page in its notebook.
    public static func days(from pages: [PageRecord], profile: JournalProfile) -> [JournalDocument] {
        assemble(pages.filter { $0.status == .reviewed }.map {
            ReviewedPage(id: $0.id, type: $0.type, page: ParsedPage(parsing: $0.transcript ?? "", profile: profile), notebookID: $0.notebookID)
        })
    }
}
