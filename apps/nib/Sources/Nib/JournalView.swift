import NibCore
import SwiftUI

enum JournalMode: String, CaseIterable {
    case days = "Days"
    case freeflow = "Freeflow"
}

/// The note being written: where, and the note it edits. Its text while typing is `AppModel.journalNoteText`, kept out
/// of observation so a keystroke redraws only the editor, not every day on screen.
struct JournalNoteDraft {
    let anchor: Comment.Anchor
    let previous: Comment?
    /// The text it opened with.
    let text: String
}

extension AppModel {
    var showsFreeflow: Bool { showsDays && journalMode == .freeflow }

    /// Reviewed pages in reading order, in this notebook when one is open.
    var journalPages: [PageRecord] {
        let reviewed = pages.filter { $0.status == .reviewed }
        if case let .notebook(notebook) = section { return reviewed.filter { $0.notebookID == notebook.id } }
        return reviewed
    }

    var selectedJournalDay: JournalDocument? { dayList.first { $0.id == selectedDayID } }

    /// The strip's pages: the open notebook's, else the notebook of the page being read.
    var stripPages: [PageRecord] {
        if case .notebook = section { return journalPages }
        let notebook = journalPageID.flatMap(page)?.notebookID ?? currentNotebookID
        return journalPages.filter { $0.notebookID == notebook }
    }

    /// A day is always selected in Days, and the strip's page is one of that day's pages.
    func restoreJournalSelection() {
        guard showsDays else { return }
        if selectedJournalDay == nil { selectedDayID = datedDays.first?.doc.id }
        guard let day = selectedJournalDay else {
            if let id = journalPageID, !journalPages.contains(where: { $0.id == id }) { journalPageID = nil }
            return
        }
        let shown = Set(journalPages.map(\.id))
        let sources = day.pageIDs.filter { shown.contains($0) }
        if !sources.contains(where: { $0 == journalPageID }) { journalPageID = sources.first }
    }

    /// Both modes read the selected day: Freeflow scrolls to it, Days shows it alone.
    func setJournalMode(_ mode: JournalMode) {
        guard mode != journalMode else { return }
        finishJournalNote()
        journalMode = mode
        restoreJournalSelection()
    }

    /// A page in the strip: the day it starts in. A page with no lines is in no day: the day stays as it is (never the
    /// newest day) and only the strip marks the page.
    func jumpToJournalPage(_ id: PageID) {
        guard journalPages.contains(where: { $0.id == id }) else { return }
        finishJournalNote()
        journalPassage = nil
        if let day = dayID(page: id, line: 0) { selectedDayID = day }
        journalPageID = id
    }

    func journalNote(_ anchor: Comment.Anchor, belongsTo doc: JournalDocument) -> Bool {
        switch anchor {
        case .day: return dayAnchor(for: doc) == anchor
        case let .line(page, line): return doc.pageIDs.contains(page) && dayID(page: page, line: line) == doc.id
        }
    }

    /// Where ⇧⌘K adds a note: the passage you clicked (in Days, if it is in the selected day; Freeflow shows every
    /// day, so whichever day it is in), else the selected day's first entry.
    var journalNoteAnchor: Comment.Anchor? {
        guard showsDays, let day = selectedJournalDay else { return nil }
        if let journalPassage, (showsFreeflow ? dayList : [day]).contains(where: { journalNote(journalPassage, belongsTo: $0) }) {
            return journalPassage
        }
        if let entry = day.entries.first, let page = entry.pageID, let line = entry.line { return .line(page: page, line: line) }
        if let heading = dayAnchor(for: day) { return heading }
        return day.pageIDs.first.map { .line(page: $0, line: 0) }
    }

    func startJournalNote(at anchor: Comment.Anchor? = nil, editing previous: Comment? = nil) {
        guard let anchor = anchor ?? journalNoteAnchor else { return }
        if journalNoteDraft?.anchor == anchor, journalNoteDraft?.previous?.id == previous?.id { return }
        finishJournalNote()
        journalPassage = anchor
        journalNoteText = previous?.text ?? ""
        journalNoteDraft = JournalNoteDraft(anchor: anchor, previous: previous, text: journalNoteText)
    }

    /// Saves the open note; an emptied note is deleted (⌘Z brings it back), an empty new one is dropped.
    func saveJournalNote() {
        guard let draft = journalNoteDraft else { return }
        let text = journalNoteText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else {
            if let previous = draft.previous {
                journalNoteDraft = nil
                setJournalNote(nil, replacing: previous)
            }
            return
        }
        journalNoteDraft = nil
        guard text != draft.previous?.text else { return }
        var note = draft.previous ?? Comment(anchor: draft.anchor, text: text)
        note.text = text
        setJournalNote(note, replacing: draft.previous, failureDraft: JournalNoteDraft(anchor: draft.anchor, previous: draft.previous, text: text))
    }

    func finishJournalNote() {
        saveJournalNote()
        journalNoteDraft = nil
    }
}

/// Days or Freeflow, in the Days toolbar.
struct JournalModePicker: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Segmented(label: "Read", options: JournalMode.allCases.map { ($0, $0.rawValue) },
                  selection: Binding(get: { model.journalMode }, set: { model.setJournalMode($0) }))
            .fixedSize()
            .help("Read one day at a time, or every day as one document")
    }
}

/// Every day as one document, in the list's order, with the same month headers and day headings as Days. The day at
/// the top is the selected day: the list, the toolbar title, the photo pane and the strip follow the scroll, and
/// choosing a day in the list scrolls to it.
struct FreeflowView: View {
    @Environment(AppModel.self) private var model
    @AppStorage("days.hideDone") private var hideDone = false

    var body: some View {
        @Bindable var model = model
        let days = model.datedDays
        if days.isEmpty {
            StateView(kind: .empty("calendar", "Reviewed pages become days"))
        } else {
            // A viewport of space after the last day, so every day, the oldest too, can scroll to the top: the day at the
            // top is the selection, and a day that could not get there would hand the selection back to the one above.
            GeometryReader { geo in ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(days.enumerated()), id: \.element.id) { index, day in
                            FreeflowDay(day: day, previous: index > 0 ? days[index - 1] : nil, hideDone: $hideDone).id(day.id)
                        }
                    }
                    .scrollTargetLayout()
                    .padding(.top, 20).padding(.bottom, max(240, geo.size.height))
                }
                .scrollPosition(id: $model.selectedDayID, anchor: .top)
                .onAppear { if let id = model.selectedDayID { reader.scrollTo(id, anchor: .top) } }
                .onChange(of: model.journalNoteDraft?.anchor) { _, anchor in
                    if let anchor { reader.scrollTo(NoteEditorTarget(anchor: anchor), anchor: .center) }
                }
            } }
            .glossaryLinks(model)
        }
    }
}

/// One day of Freeflow: a month header where the month changes (as in the list), else a rule; the first day carries
/// Hide done.
struct FreeflowDay: View {
    let day: DatedDay
    let previous: DatedDay?
    @Binding var hideDone: Bool

    var body: some View {
        let month = day.date?.formatted(.dateTime.month(.wide).year())
        VStack(alignment: .leading, spacing: 0) {
            if let month, month != previous?.date?.formatted(.dateTime.month(.wide).year()) {
                GroupHeader(title: month).padding(.top, previous == nil ? 8 : 28).padding(.bottom, 14)
            } else if previous != nil {
                Rectangle().fill(Primer.borderMuted).frame(height: 1).padding(.vertical, 28)
            }
            DayBody(doc: day.doc, hideDone: hideDone, hideDoneToggle: previous == nil ? $hideDone : nil)
        }
        .padding(.horizontal, 32)
        .frame(maxWidth: 760, alignment: .leading)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct NoteEditorTarget: Hashable {
    let anchor: Comment.Anchor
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

/// Review and Days share the same notes, including their undo history.
struct NoteHeader: View {
    @Environment(AppModel.self) private var model
    let note: Comment
    let edit: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text("My note").font(Primer.smallStrong).foregroundStyle(Primer.fgMuted)
            Button("Edit", action: edit)
                .foregroundStyle(Primer.accentFg).accessibilityLabel("Edit my note")
            Button("Delete", role: .destructive) { model.setJournalNote(nil, replacing: note) }
                .foregroundStyle(Primer.dangerFg).accessibilityLabel("Delete my note")
                .help("Delete note · Undo with ⌘Z")
        }
        .buttonStyle(.plain)
        .font(Primer.small)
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
                            NoteHeader(note: note) { model.startJournalNote(at: anchor, editing: note) }
                            Text(note.text).font(Primer.transcript).textSelection(.enabled)
                        }
                    }
                }
                if let draft = model.journalNoteDraft, draft.anchor == anchor {
                    JournalNoteEditor().id(draft.previous?.id)
                }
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
    @State private var text = ""

    var body: some View {
        let editing = model.journalNoteDraft?.previous != nil
        VStack(alignment: .leading, spacing: 6) {
            Text("My note").font(Primer.smallStrong).foregroundStyle(Primer.fgMuted)
            NoteTextEditor(text: $text, save: model.saveJournalNote, cancel: { model.journalNoteDraft = nil })
            HStack {
                // Saving an emptied note deletes it.
                Button("Save ⌘↩") { model.saveJournalNote() }.buttonStyle(.primerPrimary)
                    .disabled(!editing && text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Button("Cancel") { model.journalNoteDraft = nil }.buttonStyle(.primer)
            }
        }
        .onAppear { text = model.journalNoteText }
        .onChange(of: text) { _, now in model.journalNoteText = now }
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
