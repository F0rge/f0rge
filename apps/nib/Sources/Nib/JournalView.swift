import NibCore
import SwiftUI

enum JournalMode: String, CaseIterable {
    case days = "Days"
    case freeflow = "Freeflow"
}

struct JournalNoteDraft {
    let anchor: Comment.Anchor
    let previous: Comment?
    var text: String
}

extension AppModel {
    var showsFreeflow: Bool { showsDays && journalMode == .freeflow }

    var journalPages: [PageRecord] {
        let reviewed = pages.filter { $0.status == .reviewed }
        if case let .notebook(notebook) = section { return reviewed.filter { $0.notebookID == notebook.id } }
        return reviewed
    }

    var selectedJournalDay: JournalDocument? { dayList.first { $0.id == selectedDayID } }

    var stripPages: [PageRecord] {
        if case .notebook = section { return journalPages }
        let notebook = journalPageID.flatMap(page)?.notebookID ?? currentNotebookID
        return journalPages.filter { $0.notebookID == notebook }
    }

    func restoreJournalSelection() {
        guard showsDays else { return }
        if selectedJournalDay == nil { selectedDayID = datedDays.first?.doc.id }
        if showsFreeflow {
            if !journalPages.contains(where: { $0.id == journalPageID }) {
                journalPageID = selectedJournalDay?.pageIDs.first ?? journalPages.first?.id
            }
        } else if let selectedJournalDay {
            let candidates = Set(journalPages.map(\.id))
            let sources = selectedJournalDay.pageIDs.filter { candidates.contains($0) }
            if !sources.contains(where: { $0 == journalPageID }) { journalPageID = sources.first }
        }
    }

    func setJournalMode(_ mode: JournalMode) {
        guard mode != journalMode else { return }
        finishJournalNote()
        let passage = journalPassage ?? visibleFreeflowPassage
        if mode == .days, let page = journalPageID {
            let line: Int = if case let .line(source, offset) = passage, source == page { offset } else { 0 }
            selectedDayID = dayID(page: page, line: line)
            journalPassage = .line(page: page, line: line)
        } else if case let .line(source, _) = passage, selectedJournalDay?.pageIDs.contains(source) == true {
            journalPageID = source
        } else if let selectedJournalDay, !selectedJournalDay.pageIDs.contains(where: { $0 == journalPageID }) {
            journalPageID = selectedJournalDay.pageIDs.first
        }
        journalMode = mode
        restoreJournalSelection()
    }

    func jumpToJournalPage(_ id: PageID) {
        guard journalPages.contains(where: { $0.id == id }) else { return }
        finishJournalNote()
        journalPassage = nil
        visibleFreeflowPassage = nil
        journalPageID = id
        if !showsFreeflow { selectedDayID = dayID(page: id, line: 0) }
    }

    var journalNoteAnchor: Comment.Anchor? {
        guard showsDays else { return nil }
        if case let .line(pageID, line) = journalPassage {
            if showsFreeflow ? journalPageID == pageID : dayID(page: pageID, line: line) == selectedDayID {
                return showsFreeflow ? passageAnchor(pageID: pageID, near: line) : journalPassage
            }
        }
        if showsFreeflow {
            if case let .line(page, line) = visibleFreeflowPassage, page == journalPageID {
                return passageAnchor(pageID: page, near: line)
            }
            return (journalPageID ?? journalPages.first?.id).map { passageAnchor(pageID: $0, near: 0) }
        }
        if let day = selectedJournalDay {
            if let entry = day.entries.first, let page = entry.pageID, let line = entry.line { return .line(page: page, line: line) }
            if case let .day(date) = day.kind { return .day(date) }
            return day.pageIDs.first.map { .line(page: $0, line: 0) }
        }
        return nil
    }

    private func passageAnchor(pageID: PageID, near offset: Int) -> Comment.Anchor {
        let lines = ParsedPage(parsing: page(pageID)?.transcript ?? "", profile: profile).lines
        let line = lines.indices.dropFirst(offset).first { lines[$0].kind != .heading } ?? offset
        return .line(page: pageID, line: line)
    }

    func startJournalNote(at anchor: Comment.Anchor? = nil, editing previous: Comment? = nil) {
        guard let anchor = anchor ?? journalNoteAnchor else { return }
        if journalNoteDraft?.anchor == anchor, journalNoteDraft?.previous?.id == previous?.id { return }
        finishJournalNote()
        journalPassage = anchor
        journalNoteDraft = JournalNoteDraft(anchor: anchor, previous: previous, text: previous?.text ?? "")
    }

    func saveJournalNote() {
        guard let draft = journalNoteDraft else { return }
        let text = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        journalNoteDraft = nil
        guard text != draft.previous?.text else { return }
        var note = draft.previous ?? Comment(anchor: draft.anchor, text: text)
        note.text = text
        setJournalNote(note, replacing: draft.previous, failureDraft: draft)
    }

    func finishJournalNote() {
        saveJournalNote()
        journalNoteDraft = nil
    }
}

struct JournalTabs: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        HStack(spacing: 4) {
            ForEach(JournalMode.allCases, id: \.self) { mode in
                let selected = model.journalMode == mode
                Button { model.setJournalMode(mode) } label: {
                    Text(mode.rawValue)
                        .font(Primer.bodyStrong)
                        .foregroundStyle(selected ? Primer.fgDefault : Primer.fgMuted)
                        .padding(.horizontal, 12).frame(height: 40)
                        .contentShape(Rectangle())
                        .overlay(alignment: .bottom) {
                            if selected { Capsule().fill(Primer.borderActive).frame(height: 2).padding(.horizontal, 7) }
                        }
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
            Spacer(minLength: 4)
            Button { model.startJournalNote() } label: { Label("Add note", systemImage: "plus") }
                .buttonStyle(.primer)
                .help("Add note ⇧⌘K")
                .disabled(model.journalNoteAnchor == nil)
        }
        .padding(.horizontal, 12)
        .background(Primer.canvasSubtle)
        .overlay(alignment: .bottom) { Rectangle().fill(Primer.borderDefault).frame(height: 1) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Journal view")
    }
}

/// One scroll target per physical page. Keeping the two columns in the same row lets either side scroll both.
struct FreeflowView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let pages = model.journalPages
        if pages.isEmpty {
            StateView(kind: .empty("book", "Reviewed pages appear here"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            GeometryReader { geo in
                let photo = model.inspectorShown ? min(520, geo.size.width * 0.44) : 0
                VStack(spacing: 0) {
                    HStack(spacing: 0) {
                        header("Transcript").frame(maxWidth: .infinity, alignment: .leading)
                        if photo > 0 {
                            Divider()
                            HStack {
                                header("Page photos")
                                Spacer()
                                if let id = model.journalPageID, let page = model.page(id) {
                                    Text("Page \(page.order)").font(Primer.small).foregroundStyle(Primer.fgMuted).padding(.trailing, 16)
                                }
                            }.frame(width: photo)
                        }
                    }
                    .frame(height: 34)
                    Divider()
                    ScrollViewReader { reader in
                        ScrollView {
                            LazyVStack(spacing: 0) {
                                ForEach(pages) { page in
                                    FreeflowPage(page: page, photoWidth: photo)
                                        .frame(minHeight: page.id == pages.last?.id ? max(0, geo.size.height - 35) : nil,
                                               alignment: .top)
                                        .id(page.id)
                                }
                            }
                            .scrollTargetLayout()
                        }
                        .scrollPosition(id: Binding(
                            get: { model.journalPageID },
                            set: {
                                if let id = $0, id != model.journalPageID {
                                    model.journalPageID = id
                                    model.journalPassage = nil
                                }
                            }
                        ), anchor: .top)
                        .coordinateSpace(name: ReadingMarkers.space)
                        .onPreferenceChange(ReadingMarkers.self) { markers in
                            guard let page = model.journalPageID else { return }
                            let visible = markers.filter { $0.page == page && $0.frame.maxY > 0 }
                            model.visibleFreeflowPassage = visible.min { $0.frame.minY < $1.frame.minY }
                                .map { .line(page: $0.page, line: $0.line) }
                        }
                        .onChange(of: model.journalNoteDraft?.anchor) { _, anchor in
                            if let anchor { reader.scrollTo(NoteEditorTarget(anchor: anchor), anchor: .center) }
                        }
                    }
                }
            }
        }
    }

    private func header(_ title: String) -> some View {
        Text(title).font(Primer.smallStrong).padding(.horizontal, 16).frame(height: 34)
    }
}

struct NoteEditorTarget: Hashable {
    let anchor: Comment.Anchor
}

private struct ReadingMarkers: PreferenceKey {
    struct Marker: Equatable, Sendable {
        let page: PageID
        let line: Int
        let frame: CGRect
    }

    static let space = "nib-freeflow"
    static let defaultValue: [Marker] = []
    static func reduce(value: inout [Marker], nextValue: () -> [Marker]) { value.append(contentsOf: nextValue()) }
}

private struct FreeflowPage: View {
    @Environment(AppModel.self) private var model
    let page: PageRecord
    let photoWidth: CGFloat

    var body: some View {
        let passages = passages()
        let notes = model.comments.filter {
            if case let .line(id, _) = $0.anchor { return id == page.id }
            return false
        }
        let dayStarts = model.days.compactMap { doc -> (Int, Comment.Anchor)? in
            guard case let .day(date) = doc.kind, let start = doc.start, start.page == page.id else { return nil }
            return (start.line, .day(date))
        }
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 9) {
                    Text("Page \(page.order)").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    if passages.isEmpty {
                        JournalInlineNotes(anchor: .line(page: page.id, line: 0), notes: notes)
                    }
                    ForEach(Array(passages.enumerated()), id: \.element.id) { index, passage in
                        let anchor = Comment.Anchor.line(page: page.id, line: passage.id)
                        let limit = passages.indices.contains(index + 1) ? passages[index + 1].id : Int.max
                        if passage.heading {
                            Text(passage.text).font(Primer.heading).accessibilityAddTraits(.isHeader)
                                .padding(.top, index == 0 ? 0 : 7)
                                .background(marker(line: passage.id))
                            if let dayAnchor = dayStarts.first(where: { $0.0 == passage.id })?.1 {
                                JournalInlineNotes(
                                    anchor: dayAnchor,
                                    notes: model.comments.filter { $0.anchor == dayAnchor }
                                )
                            }
                        } else {
                            JournalPassage(anchor: anchor) {
                                HStack(alignment: .firstTextBaseline, spacing: 8) {
                                    if !passage.mark.isEmpty { Text(passage.mark).font(Primer.signifier).foregroundStyle(Primer.fgMuted) }
                                    Text(passage.text).font(Primer.transcript).lineSpacing(5).textSelection(.enabled)
                                }
                            }
                            .background(marker(line: passage.id))
                        }
                        JournalInlineNotes(anchor: anchor, notes: notes.filter {
                            guard case let .line(_, line) = $0.anchor else { return false }
                            return (index == 0 || line >= passage.id) && line < limit
                        })
                    }
                }
                .padding(.horizontal, 32).padding(.vertical, 18)
                .frame(maxWidth: .infinity, alignment: .topLeading)
                if photoWidth > 0 {
                    PagePhoto(url: model.imageURL(page))
                        .accessibilityLabel("Photo of page \(page.order)")
                        .frame(maxWidth: 430).padding(16).frame(width: photoWidth)
                        .overlay(alignment: .leading) { Rectangle().fill(Primer.borderDefault).frame(width: 1) }
                }
            }
            Divider()
        }
    }

    private func marker(line: Int) -> some View {
        GeometryReader { geo in
            Color.clear.preference(key: ReadingMarkers.self, value: [
                .init(page: page.id, line: line, frame: geo.frame(in: .named(ReadingMarkers.space))),
            ])
        }
    }

    private struct Passage: Identifiable {
        let id: Int
        let mark: String
        var text: String
        let heading: Bool
    }

    private func passages() -> [Passage] {
        let parsed = ParsedPage(parsing: page.transcript ?? "", profile: model.profile)
        var passages: [Passage] = []
        for (index, line) in parsed.lines.enumerated() {
            if line.kind == .continuation, let last = passages.indices.last, !passages[last].heading {
                passages[last].text += " " + line.text
            } else {
                passages.append(Passage(id: index, mark: line.marks, text: line.text, heading: line.kind == .heading))
            }
        }
        return passages
    }
}

struct JournalPassage<Content: View>: View {
    @Environment(AppModel.self) private var model
    @FocusState private var focused: Bool
    @State private var hovering = false
    let anchor: Comment.Anchor
    @ViewBuilder let content: Content

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .background(RoundedRectangle(cornerRadius: 4).fill(focused ? Primer.canvasSubtle : .clear))
            .focusable()
            .focused($focused)
            .onChange(of: focused) { _, value in if value { model.journalPassage = anchor } }
            .simultaneousGesture(TapGesture().onEnded { model.journalPassage = anchor })
            .onKeyPress(.return) { model.startJournalNote(at: anchor); return .handled }
            .accessibilityAction(named: Text("Add note")) { model.startJournalNote(at: anchor) }
            .overlay(alignment: .leading) {
                if hovering || focused || model.journalPassage == anchor {
                    Button { model.startJournalNote(at: anchor) } label: { Image(systemName: "plus").font(Primer.small) }
                        .buttonStyle(.primerInvisible).offset(x: -25)
                        .help("Add note ⇧⌘K").accessibilityLabel("Add note to passage")
                }
            }
            .onHover { hovering = $0 }
            .id(anchor)
    }
}

struct JournalInlineNotes: View {
    @Environment(AppModel.self) private var model
    let anchor: Comment.Anchor
    let notes: [Comment]

    var body: some View {
        if !notes.isEmpty || model.journalNoteDraft?.anchor == anchor {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(notes.sorted { $0.createdAt < $1.createdAt }) { note in
                    if model.journalNoteDraft?.previous?.id != note.id {
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 8) {
                                Text("My note").font(Primer.smallStrong).foregroundStyle(Primer.fgMuted)
                                Button("Edit") { model.startJournalNote(at: anchor, editing: note) }
                                    .buttonStyle(.plain).font(Primer.small).foregroundStyle(Primer.accentFg)
                                    .accessibilityLabel("Edit my note")
                            }
                            Text(note.text).font(Primer.transcript).textSelection(.enabled)
                        }
                    }
                }
                if model.journalNoteDraft?.anchor == anchor { JournalNoteEditor() }
            }
            .padding(.leading, 10).frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .leading) { Rectangle().fill(Primer.accentMuted).frame(width: 2) }
            .padding(.vertical, 3)
            .id(NoteEditorTarget(anchor: anchor))
        }
    }
}

private struct JournalNoteEditor: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("My note").font(Primer.smallStrong).foregroundStyle(Primer.fgMuted)
            NoteTextEditor(text: Binding(
                get: { model.journalNoteDraft?.text ?? "" },
                set: { model.journalNoteDraft?.text = $0 }
            ), save: model.saveJournalNote, cancel: { model.journalNoteDraft = nil })
            HStack {
                Button("Save ⌘↩") { model.saveJournalNote() }.buttonStyle(.primerPrimary)
                    .disabled(model.journalNoteDraft?.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty != false)
                Button("Cancel") { model.journalNoteDraft = nil }.buttonStyle(.primer)
            }
        }
    }
}

struct NoteTextEditor: View {
    @Binding var text: String
    let save: () -> Void
    let cancel: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        TextEditor(text: $text)
            .font(Primer.transcript).scrollContentBackground(.hidden)
            .frame(height: 76)
            .primerField(focused: focused)
            .focused($focused)
            .accessibilityLabel("My note")
            .onKeyPress(keys: [.return]) { press in
                guard press.modifiers.contains(.command) else { return .ignored }
                save()
                return .handled
            }
            .onExitCommand(perform: cancel)
            .onAppear { focused = true }
    }
}
