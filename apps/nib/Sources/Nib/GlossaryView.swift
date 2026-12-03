import NibCore
import SwiftUI

/// A row in the glossary list: a suggestion to decide on, or an entry.
struct GlossaryRow: Identifiable {
    var id: String
    var term: String
    var misreads: [String]
    /// Right-hand text: "fixed 3×" for a suggestion, the behaviour for an entry.
    var trailing: String
    var trailingLabel: String
    var tint: Color
    /// The list group; nil for suggestions, whose header sits above the list.
    var group: String?
}

extension GlossaryKind {
    /// Its option under "It's a".
    var title: String {
        switch self {
        case .person: "Person"
        case .project: "Project or term"
        case .acronym: "Acronym"
        case .quirk: "Habit"
        }
    }

    /// Its list group, in list order: projects and acronyms share one.
    var group: (order: Int, title: String) {
        switch self {
        case .person: (0, "People")
        case .project, .acronym: (1, "Projects & terms")
        case .quirk: (2, "Handwriting habits")
        }
    }
}

extension GlossaryEntry {
    /// What Nib does on a misread, in plain words. A habit's silent fix only ever touches date headings.
    var behaviour: (text: String, tint: Color) {
        guard mode == .fixSilently else { return ("asks you", Primer.attentionFg) }
        return (kind == .quirk ? "fixes dates" : "fixes itself", Primer.successFg)
    }
}

private func readAs(_ misreads: [String]) -> String {
    misreads.isEmpty ? "no misreads yet" : "read as \(misreads.joined(separator: ", "))"
}

struct GlossaryList: View {
    @Environment(AppModel.self) private var model
    @State private var search = ""

    var body: some View {
        @Bindable var model = model
        let hit = { (term: String, misreads: [String]) in
            search.isEmpty || ([term] + misreads).contains { $0.localizedCaseInsensitiveContains(search) }
        }
        let suggested = model.suggestions.filter { hit($0.term, $0.misreads) }.map { s in
            let n = model.timesFixed(s)
            return GlossaryRow(id: "suggestion:\(s.term)", term: s.term, misreads: s.misreads, trailing: "fixed \(n)×",
                               trailingLabel: "fixed \(n) times", tint: Primer.fgMuted)
        }
        let entries = model.glossary.filter { hit($0.term, $0.misreads) }
            .sorted { ($0.kind.group.order, $0.term.lowercased()) < ($1.kind.group.order, $1.term.lowercased()) }
            .map { e in
                GlossaryRow(id: "entry:\(e.id)", term: e.term, misreads: e.misreads, trailing: e.behaviour.text,
                            trailingLabel: e.behaviour.text, tint: e.behaviour.tint, group: e.kind.group.title)
            }

        VStack(spacing: 0) {
            TextField("Search words", text: $search).primerField().accessibilityLabel("Search words").padding(12)
            if suggested.isEmpty, entries.isEmpty {
                StateView(kind: .empty("text.alignleft", model.glossary.isEmpty && model.suggestions.isEmpty
                    ? "Words you fix often show up here" : "No matches"))
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if !suggested.isEmpty {
                            // GroupHeader's look in the accent colour.
                            Text("SUGGESTED · \(suggested.count)").font(.system(size: 11, weight: .semibold)).kerning(0.6)
                                .foregroundStyle(Primer.accentFg)
                                .accessibilityLabel("Suggested, \(suggested.count)").accessibilityAddTraits(.isHeader)
                                .padding(.horizontal, 16).padding(.top, 4).padding(.bottom, 6)
                        }
                        // One list, so ↑↓ runs through suggestions and every group.
                        SelectList(label: "Glossary", items: suggested + entries, selection: $model.selectedGlossary,
                                   scrolls: false, section: { $0.group }) { row in
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                VStack(alignment: .leading, spacing: 2) {
                                    if row.group == nil { Text(row.term).font(Primer.bodyStrong) } else { RowTitle(text: row.term) }
                                    Text(readAs(row.misreads)).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
                                }
                                .foregroundStyle(Primer.fgDefault)
                                Spacer(minLength: 8)
                                Text(row.trailing).font(Primer.small).foregroundStyle(row.tint).accessibilityLabel(row.trailingLabel)
                            }
                        }
                    }
                }
            }
        }
        .background(Primer.canvasDefault)
    }
}

struct GlossaryDetail: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let key = model.selectedGlossary ?? ""
        Group {
            if let s = model.suggestions.first(where: { "suggestion:\($0.term)" == key }) {
                SuggestionDetail(suggestion: s).id(key)
            } else if let entry = model.glossary.first(where: { "entry:\($0.id)" == key }) {
                // A fresh view per entry, so a hint typed for one entry is saved on switching and never shown on the next.
                EntryDetail(entry: entry).id(entry.id)
            } else {
                StateView(kind: .empty("text.alignleft", model.glossary.isEmpty && model.suggestions.isEmpty ? "No glossary words yet" : "Select a word"))
            }
        }
        .background(Primer.canvasDefault)
    }
}

private struct SuggestionDetail: View {
    @Environment(AppModel.self) private var model
    let suggestion: GlossarySuggestion
    @State private var draft: GlossaryEntry
    @State private var note: String

    init(suggestion: GlossarySuggestion) {
        self.suggestion = suggestion
        // Extending a known word starts from its settings; a new word asks before fixing.
        _draft = State(initialValue: GlossaryEntry(term: suggestion.term, kind: .person, misreads: suggestion.misreads))
        _note = State(initialValue: "")
    }

    var body: some View {
        let s = suggestion
        let dates = model.fixDays(s).map { " (\($0))" } ?? ""
        let times = model.timesFixed(s) == 1 ? "once" : "\(model.timesFixed(s)) times"
        DetailPage {
            VStack(alignment: .leading, spacing: 4) {
                Text("Suggested from your fixes").font(Primer.smallStrong).foregroundStyle(Primer.accentFg)
                Text(s.term).font(.system(size: 28, weight: .semibold)).accessibilityAddTraits(.isHeader)
            }
            Text("You changed \(s.misreads.formatted(.list(type: .or))) to \(s.term) \(times)\(dates). Add it so Nib knows the word?")
                .font(Primer.body).foregroundStyle(Primer.fgDefault).fixedSize(horizontal: false, vertical: true)
            EntrySettings(entry: $draft, misreads: s.misreads, note: $note)
            HStack(spacing: 8) {
                Button("Add to glossary") {
                    model.addSuggestion(s, kind: draft.kind, mode: draft.mode, note: note.isEmpty ? nil : note)
                }
                .buttonStyle(PrimerButtonStyle(kind: .primary, height: 32))
                Button("Not now") { model.dismiss(s) }.buttonStyle(PrimerButtonStyle(height: 32))
            }
            AppearsIn(entry: draft)
        }
        .onAppear {
            guard let known = model.glossary.first(where: { $0.term.lowercased() == s.term.lowercased() }) else { return }
            draft.kind = known.kind
            draft.mode = known.mode
            note = known.note ?? ""
        }
    }
}

private struct EntryDetail: View {
    @Environment(AppModel.self) private var model
    let entry: GlossaryEntry
    @State private var note = ""
    @State private var confirmRemove = false

    var body: some View {
        let saved = Binding(get: { entry }, set: { model.save($0) })
        DetailPage {
            Text(entry.term).font(.system(size: 28, weight: .semibold)).accessibilityAddTraits(.isHeader)
            EntrySettings(entry: saved, misreads: entry.misreads, note: $note, editMisreads: true, commitNote: saveNote)
            AppearsIn(entry: entry)
            Button("Remove from glossary") { confirmRemove = true }
                .buttonStyle(.plain).font(Primer.body).foregroundStyle(Primer.dangerFg)
                .confirmationDialog("Remove \(entry.term) from the glossary?", isPresented: $confirmRemove) {
                    Button("Remove", role: .destructive) { model.deleteGlossary(entry) }
                }
        }
        .onAppear { note = entry.note ?? "" }
        .onDisappear(perform: saveNote)
    }

    private func saveNote() {
        // Skipped once the entry is removed, which would otherwise save it back.
        guard note != (entry.note ?? ""), var current = model.glossary.first(where: { $0.id == entry.id }) else { return }
        current.note = note.isEmpty ? nil : note
        model.save(current)
    }
}

/// The detail column's scrolling page.
private struct DetailPage<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) { content }
                .padding(.horizontal, 24).padding(.vertical, 20)
                .frame(maxWidth: 680, alignment: .leading)
        }
    }
}

/// The card both details share: what the word is, what Nib does on a misread, and a hint for the reader.
private struct EntrySettings: View {
    @Binding var entry: GlossaryEntry
    var misreads: [String]
    @Binding var note: String
    var editMisreads = false
    var commitNote: () -> Void = {}
    @AppStorage(ReaderSettings.main) private var mainReader = Provider.claude.rawValue
    @State private var adding = false
    @State private var newMisread = ""
    @FocusState private var addFocused: Bool

    var body: some View {
        let reader = Provider(rawValue: mainReader)?.title ?? "the reader"
        let kind = Binding(get: { entry.kind }, set: { k in
            var next = entry
            next.kind = k
            // A habit is never fixed in body text.
            if k == .quirk { next.mode = .highlight }
            entry = next
        })
        let mode = Binding(get: { entry.mode }, set: { m in var next = entry; next.mode = m; entry = next })
        RowGroup {
            Row(label: "It's a") {
                Segmented(label: "It's a", options: GlossaryKind.allCases.map { ($0, $0.title) }, selection: kind).fixedSize()
            }
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(misreads.isEmpty ? "When \(reader) misreads it" : "When \(reader) writes \(misreads.joined(separator: ", "))")
                    if entry.kind == .quirk {
                        Text("A habit can be right as written, so Nib asks.").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                // ponytail: "Fix in dates" only shows for a habit that already fixes date headings (set before this design).
                let options: [(GlossaryMode, String)] = entry.kind != .quirk ? [(.fixSilently, "Fix it to \(entry.term)"), (.highlight, "Ask me")]
                    : entry.mode == .fixSilently ? [(.fixSilently, "Fix in dates"), (.highlight, "Ask me")] : [(.highlight, "Ask me")]
                Segmented(label: "On a misread", options: options, selection: mode).fixedSize()
            }
            if editMisreads { misreadRow }
            Row(label: "Hint for \(reader)") {
                TextField("e.g. a friend from the climbing club", text: $note).primerField().frame(width: 260)
                    .onSubmit(commitNote)
                    .accessibilityLabel("Hint for \(reader)")
            }
        }
    }

    private var misreadRow: some View {
        Row(label: "Read as") {
            FlowLayout(spacing: 6, lineSpacing: 6) {
                ForEach(entry.misreads, id: \.self) { m in
                    HStack(spacing: 4) {
                        Text(m).font(Primer.mono)
                        Button { entry.misreads.removeAll { $0 == m } } label: {
                            Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).foregroundStyle(Primer.fgMuted)
                                .frame(width: 16, height: 16).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain).accessibilityLabel("Remove \(m)")
                    }
                    .padding(.horizontal, 8).padding(.vertical, 2)
                    .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.attentionSubtle))
                    .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.attentionMuted))
                }
                if adding {
                    TextField("Misread", text: $newMisread).primerField().frame(width: 120).focused($addFocused)
                        .onSubmit(addMisread).onExitCommand { adding = false; newMisread = "" }
                        .onChange(of: addFocused) { _, now in if !now { addMisread() } }  // clicking away keeps what was typed
                        .accessibilityLabel("New misread")
                } else {
                    Button("+ add") { adding = true; addFocused = true }
                        .buttonStyle(PrimerButtonStyle(kind: .invisible, height: 22)).accessibilityLabel("Add misread")
                }
            }
            .frame(maxWidth: 320, alignment: .trailing)
        }
    }

    private func addMisread() {
        let m = newMisread.trimmingCharacters(in: .whitespaces)
        let known = ([entry.term] + entry.misreads).map { $0.lowercased() }
        if !m.isEmpty, !known.contains(m.lowercased()) { entry.misreads.append(m) }
        newMisread = ""
        adding = false
    }
}

/// Days whose text mentions the word, each a link to the day.
private struct AppearsIn: View {
    @Environment(AppModel.self) private var model
    let entry: GlossaryEntry

    var body: some View {
        let mentions = model.mentions(of: entry)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) { Text("Appears in").font(Primer.bodyStrong); Counter(value: mentions.count) }
            if mentions.isEmpty {
                Text("No days yet").font(Primer.small).foregroundStyle(Primer.fgMuted)
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(mentions.enumerated()), id: \.offset) { i, m in
                        Button { model.openDay(m.doc.id) } label: {
                            HStack(alignment: .firstTextBaseline, spacing: 12) {
                                Text(DayFormat.title(m.doc)).font(Primer.small).foregroundStyle(Primer.fgMuted).frame(width: 80, alignment: .leading)
                                Text(m.line).font(Primer.body).foregroundStyle(Primer.fgDefault).frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .padding(.horizontal, 12).padding(.vertical, 8)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityHint("Opens the day")
                        .overlay(alignment: .top) { if i > 0 { Rectangle().fill(Primer.borderDefault).frame(height: 1) } }
                    }
                }
                .primerBox()
            }
        }
    }
}

extension AppModel {
    /// The corrections behind a suggestion: its term typed over one of its misreads.
    func backing(_ s: GlossarySuggestion) -> [CorrectionRecord] {
        let misreads = Set(s.misreads.map { $0.lowercased() })
        return corrections.filter { c in
            c.resolution.suggestsGlossary && c.final.lowercased() == s.term.lowercased()
                && [c.mainReading, c.secondReading].contains { $0.map { misreads.contains($0.lowercased()) } == true }
        }
    }

    func timesFixed(_ s: GlossarySuggestion) -> Int {
        let n = backing(s).count
        return n > 0 ? n : s.count
    }

    /// "4, 7 and 9 Sep": the days of the suggestion's corrections, a month named once per run. Nil if any day is unknown.
    func fixDays(_ s: GlossarySuggestion) -> String? {
        var dates = Set<JournalDate>()
        for c in backing(s) {
            guard let id = dayID(page: c.pageID, line: c.line), case let .day(d)? = days.first(where: { $0.id == id })?.kind, d.isValid
            else { return nil }
            dates.insert(d)
        }
        let sorted = dates.sorted()
        guard !sorted.isEmpty else { return nil }
        let months = Calendar.current.shortMonthSymbols
        return sorted.enumerated().map { i, d in
            let sameMonthNext = i + 1 < sorted.count && (sorted[i + 1].year, sorted[i + 1].month) == (d.year, d.month)
            return sameMonthNext ? "\(d.day)" : "\(d.day) \(months[d.month - 1])"
        }
        .formatted(.list(type: .and))
    }

    /// Days that mention the term, with the line that does.
    func mentions(of entry: GlossaryEntry) -> [(doc: JournalDocument, line: String)] {
        Glossary(glossary).documents(mentioning: entry, in: days).flatMap { doc in
            doc.entries.filter { $0.text.localizedCaseInsensitiveContains(entry.term) }.map { (doc, $0.text) }
        }
    }
}
