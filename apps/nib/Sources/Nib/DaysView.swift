import AppKit
import NibCore
import SwiftUI

/// A day with the date it sorts and groups under. Monthly reviews and undated pages take the date of the day
/// written before them; pages before the first dated day have none and sort last.
struct DatedDay: Identifiable {
    let doc: JournalDocument
    let date: Date?
    var id: String { doc.id }
}

extension AppModel {
    var showsDays: Bool {
        switch section {
        case .days, .notebook: true
        default: false
        }
    }

    /// Freeflow renders every heading at once. Only the draft's own day can show its editor.
    func headingNoteAnchors(for doc: JournalDocument, notes: [Comment]) -> [Comment.Anchor] {
        var anchors = notes.map(\.anchor)
        if let heading = dayAnchor(for: doc) { anchors.insert(heading, at: 0) }
        if let anchor = journalNoteDraft?.anchor, case let .line(page, line) = anchor,
           journalNote(anchor, belongsTo: doc), !doc.entries.contains(where: { $0.pageID == page && $0.line == line }) {
            anchors.append(anchor)
        }
        var seen = Set<Comment.Anchor>()
        return anchors.filter { seen.insert($0).inserted }
    }

    /// `dayList` newest date first, ties in reverse journal order.
    // dayList is still in journal order (monthly reviews and undated pages sit where written), so the view sorts.
    // ponytail: re-sorted on each read (list, arrows, menu); cache in AppModel if days reach the thousands.
    var datedDays: [DatedDay] {
        var last: Date?
        let dated = dayList.reversed().map { doc in
            if case let .day(d) = doc.kind, let date = DayFormat.date(d) { last = date }
            return DatedDay(doc: doc, date: last)
        }
        return dated.enumerated().sorted { a, b in
            switch (a.element.date, b.element.date) {
            case let (x?, y?): x == y ? a.offset > b.offset : x > y
            case (nil, nil): a.offset > b.offset
            case (nil, _): false
            case (_, nil): true
            }
        }.map(\.element)
    }

    /// ⌘[ ⌘] and the toolbar arrows: Days in the list's date order (in both reading modes), everything else through
    /// `stepPage`.
    func go(_ delta: Int) {
        guard showsDays else { return stepPage(delta) }
        let list = datedDays
        guard let i = list.firstIndex(where: { $0.id == selectedDayID }), list.indices.contains(i + delta) else { return }
        finishJournalNote()
        journalPassage = nil
        selectedDayID = list[i + delta].id
    }

    func canGo(_ delta: Int) -> Bool {
        guard showsDays else { return canStep(delta) }
        let list = datedDays
        guard let i = list.firstIndex(where: { $0.id == selectedDayID }) else { return false }
        return list.indices.contains(i + delta)
    }

    /// "Page 3", "Pages 19–20".
    func pagesLabel(_ doc: JournalDocument) -> String {
        let n = pageNumbers(doc)
        return (n.count == 1 ? "Page " : "Pages ") + DaySummary.span(n)
    }

    func pageNumbers(_ doc: JournalDocument) -> [Int] { doc.pageIDs.compactMap { page($0).map(pageNumber) } }

    func isDone(_ entry: Entry) -> Bool {
        entry.signifier.flatMap { profile.signifier(for: $0)?.meaning } == .task(.done)
    }
}

/// Task, unreadable-word and comment counts for a day's row and heading.
struct DaySummary {
    var tasks = 0, open = 0, done = 0, unreadable = 0, comments = 0

    @MainActor init(_ doc: JournalDocument, model: AppModel) {
        for e in doc.entries {
            if let s = e.signifier, case let .task(state)? = model.profile.signifier(for: s)?.meaning {
                tasks += 1
                if state == .open || state == .scheduled { open += 1 }
                if state == .done { done += 1 }
            }
        }
        unreadable = doc.unreadableCount
        comments = model.comments(for: doc).count
    }

    /// "2 open", or "all done" once no task is open.
    var taskText: String? { tasks == 0 ? nil : open > 0 ? "\(open) open" : "all done" }

    /// "3", "19–20", "3, 7".
    static func span(_ numbers: [Int]) -> String {
        let n = numbers.sorted()
        guard let first = n.first, let last = n.last, n.count > 1 else { return n.first.map(String.init) ?? "" }
        return n == Array(first...last) ? "\(first)–\(last)" : n.map(String.init).joined(separator: ", ")
    }
}

struct DayList: View {
    enum Filter: String, CaseIterable { case all = "All", open = "Open tasks", unreadable = "Unreadable", comments = "My notes" }

    private struct Row: Identifiable {
        let day: DatedDay
        let summary: DaySummary
        var id: String { day.id }
    }

    @Environment(AppModel.self) private var model
    @State private var search = ""
    @State private var filter = Filter.all

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            TextField("Search", text: $search).primerField().accessibilityLabel("Search days")
                .padding(.horizontal, 12).padding(.top, 12)
            FlowLayout(spacing: 6) {
                ForEach(Filter.allCases, id: \.self) { chip($0) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Show")
            let rows = model.datedDays.map { Row(day: $0, summary: DaySummary($0.doc, model: model)) }.filter(matches)
            if rows.isEmpty {
                StateView(kind: .empty("calendar", search.isEmpty && filter == .all ? "No days yet" : "No matches"))
            } else {
                SelectList(label: "Days", items: rows, selection: $model.selectedDayID,
                           section: { $0.day.date?.formatted(.dateTime.month(.wide).year()) }) { row in
                    DayRow(day: row.day, summary: row.summary)
                }
            }
        }
        .background(Primer.canvasDefault)
    }

    private func matches(_ row: Row) -> Bool {
        let doc = row.day.doc, s = row.summary
        let shown = switch filter {
        case .all: true
        case .open: s.open > 0
        case .unreadable: s.unreadable > 0
        case .comments: s.comments > 0
        }
        return shown && (search.isEmpty || doc.text.localizedCaseInsensitiveContains(search)
            || DayFormat.title(doc, long: true).localizedCaseInsensitiveContains(search))
    }

    private func chip(_ f: Filter) -> some View {
        let on = filter == f
        return Button { filter = f } label: {
            Text(f.rawValue)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(on ? Primer.fgDefault : Primer.fgMuted)
                .padding(.horizontal, 10)
                .frame(height: 24)
                .background(Capsule().fill(on ? Primer.neutralMuted : .clear))
                .overlay(Capsule().strokeBorder(on ? .clear : Primer.borderDefault))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? [.isSelected] : [])
    }
}

/// Day number over the weekday; the first entry over "2 open · [?] 1 · 1 comment · p. 3".
private struct DayRow: View {
    @Environment(AppModel.self) private var model
    let day: DatedDay
    let summary: DaySummary

    var body: some View {
        let doc = day.doc
        let date: Date? = if case let .day(d) = doc.kind { DayFormat.date(d) } else { nil }
        let first = date == nil ? DayFormat.title(doc) : doc.entries.first?.text ?? ""
        let meta = self.meta
        HStack(alignment: .top, spacing: 10) {
            VStack(spacing: 0) {
                if let date {
                    Text(date.formatted(.dateTime.day())).font(.system(size: 18, weight: .semibold)).foregroundStyle(Primer.fgDefault)
                    Text(date.formatted(.dateTime.weekday(.abbreviated))).font(.system(size: 11)).foregroundStyle(Primer.fgMuted)
                } else {
                    Image(systemName: "doc.text").font(.system(size: 14)).foregroundStyle(Primer.fgMuted).padding(.top, 3)
                }
            }
            .frame(width: 30)
            VStack(alignment: .leading, spacing: 3) {
                RowTitle(text: first).foregroundStyle(Primer.fgDefault).lineLimit(1)
                Text(meta.map(\.text).joined(separator: " · ")).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
            }
            .padding(.top, 2)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(([DayFormat.title(doc, long: true), first] + meta.map(\.spoken)).filter { !$0.isEmpty }.joined(separator: ", "))
    }

    private var meta: [(text: String, spoken: String)] {
        let s = summary, pages = model.pageNumbers(day.doc)
        var parts: [(String, String)] = []
        if let t = s.taskText { parts.append((t, t)) }
        if s.unreadable > 0 { parts.append(("[?] \(s.unreadable)", "\(s.unreadable) unreadable")) }
        if s.comments > 0 { let t = s.comments == 1 ? "1 note" : "\(s.comments) notes"; parts.append((t, t)) }
        if !pages.isEmpty { parts.append(("p. " + DaySummary.span(pages), model.pagesLabel(day.doc))) }
        return parts
    }
}

struct DayDetail: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if model.showsFreeflow {
                FreeflowView()
            } else if let doc = model.days.first(where: { $0.id == model.selectedDayID }) {
                DayPage(doc: doc).id(doc.id)
            } else {
                StateView(kind: .empty("calendar", model.days.isEmpty ? "Reviewed pages become days" : "No day selected"))
            }
        }
        .background(Primer.canvasDefault)
        .toolbar { DayToolbar() }
    }
}

/// Arrows and title at the leading edge; Days or Freeflow, Edit and Export, then the grey group with the page strip and
/// photo-pane toggles.
struct DayToolbar: ToolbarContent {
    @Environment(AppModel.self) private var model

    var body: some ToolbarContent {
        PageArrows()
        ToolbarItem(placement: .primaryAction) { JournalModePicker() }
            .ownBackground()
        if let doc = model.days.first(where: { $0.id == model.selectedDayID }) {
            ToolbarItem(placement: .primaryAction) {
                Button("Edit") { if let id = doc.pageIDs.first { model.edit(page: id) } }
                    .buttonStyle(PrimerButtonStyle(capsule: true)).help("Edit in Review")
            }
            .ownBackground()
            ToolbarItem(placement: .primaryAction) {
                Menu("Export") {
                    Button("Markdown…") { Exporter.markdown([doc], profile: model.profile, name: DayFormat.title(doc)) }
                    Button("PDF…") { Exporter.pdf([doc], profile: model.profile, name: DayFormat.title(doc)) }
                }
                .menuStyle(.button)
                .buttonStyle(PrimerButtonStyle(capsule: true))
                .tint(Primer.fgDefault)
                .fixedSize()
            }
            .ownBackground()
        }
        PaneToolbarItems(pane: "Photo", strip: true)
    }
}

/// One day on its own: the day as written, scrolled to the passage you were reading.
struct DayPage: View {
    @Environment(AppModel.self) private var model
    let doc: JournalDocument
    @AppStorage("days.hideDone") private var hideDone = false

    var body: some View {
        ScrollViewReader { reader in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    DayBody(doc: doc, hideDone: hideDone, hideDoneToggle: $hideDone)
                }
                .padding(.horizontal, 32).padding(.top, 20).padding(.bottom, 40)
                .frame(maxWidth: 760, alignment: .leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .onAppear {
                if let anchor = model.journalPassage { reader.scrollTo(anchor, anchor: .top) }
            }
            .onChange(of: model.journalNoteDraft?.anchor) { _, anchor in
                if let anchor { reader.scrollTo(NoteEditorTarget(anchor: anchor), anchor: .center) }
            }
        }
        .glossaryLinks(model)
    }
}

extension View {
    /// Glossary terms in a day open their entry.
    func glossaryLinks(_ model: AppModel) -> some View {
        environment(\.openURL, OpenURLAction { url in
            if url.scheme == "nib-glossary", let id = UUID(uuidString: url.host() ?? "") { model.openGlossary(id); return .handled }
            return .systemAction
        })
    }
}

/// The day as written: heading, entries with their original marks, each with the notes on it and an Add note
/// beside it. Days shows one; Freeflow stacks them, with one Hide done above them all (`hideDoneToggle` nil).
struct DayBody: View {
    @Environment(AppModel.self) private var model
    let doc: JournalDocument
    let hideDone: Bool
    var hideDoneToggle: Binding<Bool>? = nil

    var body: some View {
        let summary = DaySummary(doc, model: model)
        let notes = model.comments(for: doc)
        VStack(alignment: .leading, spacing: 0) {
            if let anchor = model.dayAnchor(for: doc) {
                JournalPassage(anchor: anchor) { VStack(alignment: .leading, spacing: 0) { heading(summary) } }
            } else {
                heading(summary)
            }
            headingNotes(notes.filter { entryIndex(of: $0) == nil })
            if let hideDoneToggle {
                HStack {
                    Text("As written").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    Spacer()
                    Toggle("Hide done", isOn: hideDoneToggle).toggleStyle(.checkbox).font(Primer.small).foregroundStyle(Primer.fgMuted)
                }
                .padding(.top, 20).padding(.bottom, 10)
                .overlay(alignment: .bottom) { Rectangle().fill(Primer.borderDefault).frame(height: 1) }
                .padding(.bottom, 12)
            } else {
                Spacer().frame(height: 14)
            }
            ForEach(Array(doc.entries.enumerated()), id: \.offset) { index, entry in
                if let page = entry.pageID, let lineNumber = entry.line {
                    let anchor = Comment.Anchor.line(page: page, line: lineNumber)
                    if !(hideDone && model.isDone(entry)) || model.journalNoteDraft?.anchor == anchor {
                        JournalPassage(anchor: anchor) { line(entry) }
                    }
                    JournalInlineNotes(anchor: anchor, notes: notes.filter { entryIndex(of: $0) == index })
                } else if !(hideDone && model.isDone(entry)) {
                    line(entry)
                }
            }
        }
    }

    @ViewBuilder private func heading(_ s: DaySummary) -> some View {
        let date: Date? = if case let .day(d) = doc.kind { DayFormat.date(d) } else { nil }
        if let date {
            Text(date.formatted(.dateTime.weekday(.wide))).font(.system(size: 13)).foregroundStyle(Primer.fgMuted)
        }
        Text(date?.formatted(.dateTime.day().month(.wide).year()) ?? DayFormat.title(doc, long: true))
            .font(.system(size: 26, weight: .semibold)).foregroundStyle(Primer.fgDefault)
            .accessibilityAddTraits(.isHeader)
        let first = doc.pageIDs.first.flatMap(model.page)
        let meta = [model.pagesLabel(doc), first.flatMap(model.notebookName),
                    s.open > 0 ? "\(s.open) open" : nil, s.done > 0 ? "\(s.done) done" : nil]
        Text(meta.compactMap { $0 }.joined(separator: " · ")).font(Primer.small).foregroundStyle(Primer.fgMuted).padding(.top, 4)
    }

    /// The original marks in a fixed monospace column; done entries in grey, never struck through.
    private func line(_ entry: Entry) -> some View {
        let done = model.isDone(entry)
        let marks = (entry.modifiers + [entry.signifier ?? ""]).joined(separator: " ")
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(marks).font(Primer.signifier).foregroundStyle(Primer.fgMuted)
                .frame(minWidth: 28, alignment: .leading).fixedSize()
                .accessibilityLabel(entry.signifier.flatMap { model.profile.signifier(for: $0)?.name } ?? marks)
            Text(styled(entry.text)).font(Primer.transcript).foregroundStyle(done ? Primer.fgMuted : Primer.fgDefault)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .lineSpacing(5)
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    /// Glossary terms linked; `[?]` with a dashed grey underline.
    private func styled(_ text: String) -> AttributedString {
        var s = AttributedString(text)
        for entry in model.glossary where entry.kind != .quirk {
            var search = s.startIndex
            while let r = s[search...].range(of: entry.term, options: .caseInsensitive) {
                let before = r.lowerBound == s.startIndex ? nil : s.characters[s.characters.index(before: r.lowerBound)]
                let after = r.upperBound == s.endIndex ? nil : s.characters[r.upperBound]
                if !(before?.isLetter ?? false), !(after?.isLetter ?? false) {
                    s[r].link = URL(string: "nib-glossary://\(entry.id.uuidString)")
                    s[r].foregroundColor = Primer.accentFg
                }
                search = r.upperBound
            }
        }
        var search = s.startIndex
        while let r = s[search...].range(of: "[?]") {
            s[r].underlineStyle = Text.LineStyle(pattern: .dash, color: Primer.fgMuted)
            search = r.upperBound
        }
        return s
    }

    /// The entry a note sits under (a line note on a continuation goes with the entry it continues); nil for a day
    /// note or a note on the heading line, which sit under the heading.
    private func entryIndex(of note: Comment) -> Int? {
        guard case let .line(page, line) = note.anchor else { return nil }
        return doc.entryIndex(page: page, line: line)
    }

    private func headingNotes(_ notes: [Comment]) -> some View {
        ForEach(model.headingNoteAnchors(for: doc, notes: notes), id: \.self) { anchor in
            JournalInlineNotes(anchor: anchor, notes: notes.filter { $0.anchor == anchor }).padding(.top, 8)
        }
    }
}

/// The trailing pane in Days: the day's page photos, captioned when the day spans pages.
struct DayPhotos: View {
    @Environment(AppModel.self) private var model
    let doc: JournalDocument

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                ForEach(doc.pageIDs, id: \.self) { id in
                    if let page = model.page(id) {
                        VStack(alignment: .leading, spacing: 6) {
                            if doc.pageIDs.count > 1 { Text("Page \(model.pageNumber(page))").font(Primer.small).foregroundStyle(Primer.fgMuted) }
                            PagePhoto(url: model.imageURL(page)).accessibilityLabel("Photo of page \(model.pageNumber(page))")
                        }
                    }
                }
            }
            .padding(16)
        }
        .background(Primer.canvasDefault)
    }
}

/// A page photo at the pane's width, decoded off the main actor.
struct PagePhoto: View {
    let url: URL?
    var maxEdge = 1600
    @State private var image: NSImage?

    var body: some View {
        Group {
            if let image {
                Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
            } else {
                Primer.canvasSubtle.aspectRatio(0.7, contentMode: .fit)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isImage)
        .task(id: url) {
            let url = url, edge = maxEdge
            image = await Task.detached { url.flatMap { try? PageImaging.load($0, maxEdge: edge) }.map { NSImage(cgImage: $0, size: .zero) } }.value
        }
    }
}

/// Markdown and PDF export through a save panel.
@MainActor
enum Exporter {
    static func markdown(_ docs: [JournalDocument], profile: JournalProfile, name: String) {
        let text = docs.map(markdown).joined(separator: "\n")
        save(name: name, ext: "md") { try Data(text.utf8).write(to: $0) }
    }

    /// One Markdown file per day (or monthly review, or undated page) in a folder you choose.
    static func markdownFiles(_ docs: [JournalDocument]) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.prompt = "Export"
        guard panel.runModal() == .OK, let folder = panel.url else { return }
        do {
            var used: [String: Int] = [:]
            for doc in docs {
                var name = switch doc.kind {
                case let .day(d): DateFormat.yearMonthDay.format(d)
                case .monthlyReview: "Monthly review"
                case .undated: "Undated"
                }
                used[name, default: 0] += 1
                if used[name]! > 1 { name += " \(used[name]!)" }
                try Data(markdown(doc).utf8).write(to: folder.appending(path: "\(name).md"), options: .atomic)
            }
            NSWorkspace.shared.activateFileViewerSelecting([folder])
        } catch {
            NSAlert(error: error).runModal()
        }
    }

    private static func markdown(_ doc: JournalDocument) -> String {
        "# \(DayFormat.title(doc, long: true))\n\n" + doc.entries.map { "- " + $0.rendered }.joined(separator: "\n") + "\n"
    }

    /// One PDF page per document.
    static func pdf(_ docs: [JournalDocument], profile: JournalProfile, name: String) {
        save(name: name, ext: "pdf") { url in
            guard let ctx = CGContext(url as CFURL, mediaBox: nil, nil) else { throw CocoaError(.fileWriteUnknown) }
            for doc in docs {
                let view = VStack(alignment: .leading, spacing: 4) {
                    Text(DayFormat.title(doc, long: true)).font(.system(size: 16, weight: .semibold)).padding(.bottom, 8)
                    ForEach(Array(doc.entries.enumerated()), id: \.offset) { _, e in Text(e.rendered).font(.system(size: 12)) }
                }
                .padding(40)
                .frame(width: 595, alignment: .topLeading)
                .frame(minHeight: 842, alignment: .topLeading)
                .foregroundStyle(.black)
                .background(.white)
                ImageRenderer(content: view).render { size, draw in
                    var box = CGRect(origin: .zero, size: size)
                    ctx.beginPage(mediaBox: &box)
                    draw(ctx)
                    ctx.endPage()
                }
            }
            ctx.closePDF()
        }
    }

    static func save(name: String, ext: String, write: (URL) throws -> Void) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "\(name).\(ext)"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do { try write(url) } catch { NSAlert(error: error).runModal() }
    }
}
