import JournalCore
import SwiftUI

/// A row in the glossary list: a suggestion to decide on, or an entry.
struct GlossaryRow: Identifiable {
    var id: String
    var term: String
    var sub: String
    var suggestion: GlossarySuggestion?
}

extension GlossaryKind {
    var title: String { rawValue.capitalized }
    var plural: String {
        switch self {
        case .person: "People"
        case .project: "Projects"
        case .acronym: "Acronyms"
        case .quirk: "Quirks"
        }
    }
    /// The kind filter's segment: five text labels do not fit the list column.
    var icon: String {
        switch self {
        case .person: "person.2"
        case .project: "folder"
        case .acronym: "textformat.abc"
        case .quirk: "scribble.variable"
        }
    }
}

struct GlossaryList: View {
    @Environment(AppModel.self) private var model
    @State private var filter = ""

    var body: some View {
        @Bindable var model = model
        let matches = { (s: String) in filter.isEmpty || s.localizedCaseInsensitiveContains(filter) }
        let suggested = model.suggestions.filter { matches($0.term) && model.glossaryFilter == nil }.map {
            GlossaryRow(id: "suggestion:\($0.term)", term: $0.term, sub: $0.misreads.joined(separator: ", "), suggestion: $0)
        }
        let entries = model.glossary.filter { matches($0.term) && (model.glossaryFilter == nil || $0.kind == model.glossaryFilter) }
            .sorted { $0.term.localizedCompare($1.term) == .orderedAscending }
            .map { GlossaryRow(id: "entry:\($0.id)", term: $0.term, sub: $0.misreads.joined(separator: ", ")) }

        VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: 8) {
                TextField("Filter", text: $filter).primerField().accessibilityLabel("Filter glossary")
                Segmented(label: "Kind", options: [(GlossaryKind?.none, "All")] + GlossaryKind.allCases.map { (Optional($0), $0.plural) },
                          selection: $model.glossaryFilter, fill: true, icon: { $0?.icon })
            }
            .padding(12)
            if suggested.isEmpty, entries.isEmpty {
                StateView(kind: .empty("text.alignleft", model.glossary.isEmpty ? "Corrections you make suggest words here" : "No matches"))
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if !suggested.isEmpty {
                            header("Suggested")
                            list(suggested)
                        }
                        header("Glossary · \(entries.count)")
                        list(entries)
                    }
                }
            }
        }
        .background(Primer.canvasDefault)
    }

    private func header(_ text: String) -> some View {
        Text(text).font(Primer.smallStrong).foregroundStyle(Primer.fgMuted).padding(.horizontal, 16).padding(.top, 10).padding(.bottom, 4)
    }

    private func list(_ rows: [GlossaryRow]) -> some View {
        SelectList(label: "Glossary", items: rows, selection: Binding(get: { model.selectedGlossary }, set: { model.selectedGlossary = $0 }),
                   scrolls: false) { row in
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    RowTitle(text: row.term).foregroundStyle(Primer.fgDefault)
                    Spacer()
                    if row.suggestion != nil { Circle().fill(Primer.accentFg).frame(width: 8, height: 8).accessibilityLabel("Suggested") }
                }
                if !row.sub.isEmpty { Text(row.sub).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1) }
            }
        }
    }
}

struct GlossaryDetail: View {
    @Environment(AppModel.self) private var model
    @State private var suggestedKind = GlossaryKind.person

    var body: some View {
        let key = model.selectedGlossary ?? ""
        Group {
            if key.hasPrefix("suggestion:"), let s = model.suggestions.first(where: { "suggestion:\($0.term)" == key }) {
                suggestion(s)
            } else if let entry = model.glossary.first(where: { "entry:\($0.id)" == key }) {
                // A fresh view per entry, so a note typed for one entry is saved on switching and never shown on the next.
                EntryDetail(entry: entry).id(entry.id)
            } else {
                StateView(kind: .empty("text.alignleft", model.glossary.isEmpty && model.suggestions.isEmpty ? "No glossary words yet" : "Select a word"))
            }
        }
        .background(Primer.canvasDefault)
    }

    private func suggestion(_ s: GlossarySuggestion) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 8) {
                    Text(s.term).font(Primer.title)
                    Menu(suggestedKind.title) {
                        ForEach(GlossaryKind.allCases, id: \.self) { k in Button(k.title) { suggestedKind = k } }
                    }
                    .menuStyle(.borderlessButton).fixedSize().font(Primer.small)
                    .accessibilityLabel("Kind, \(suggestedKind.title)")
                }
                .padding(.bottom, 12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .overlay(alignment: .bottom) { Rectangle().fill(Primer.borderDefault).frame(height: 1) }

                HStack(alignment: .center, spacing: 16) {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(Array(model.evidence(for: s).enumerated()), id: \.offset) { _, e in
                            HStack(spacing: 4) {
                                Text("Page \(e.page):")
                                Text(e.from).strikethrough().foregroundStyle(Primer.fgMuted)
                                Text("→")
                                Text(e.to).bold()
                            }
                            .accessibilityElement(children: .combine)
                        }
                    }
                    .font(Primer.body)
                    Spacer()
                    Button("Dismiss") { model.dismiss(s) }.buttonStyle(PrimerButtonStyle(height: 32))
                    Button("Add") { model.addSuggestion(s, kind: suggestedKind) }.buttonStyle(PrimerButtonStyle(kind: .primary, height: 32))
                }
                .padding(.horizontal, 16).padding(.vertical, 12)
                .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.accentSubtle))
                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.accentMuted))

                misreads(s.misreads, term: s.term)
            }
            .padding(.horizontal, 24).padding(.vertical, 20)
            .frame(maxWidth: 760, alignment: .leading)
        }
    }
}

private func misreads(_ list: [String], term: String) -> some View {
    VStack(alignment: .leading, spacing: 8) {
        Text("Misreads").font(Primer.bodyStrong)
        HStack(spacing: 6) {
            ForEach(list, id: \.self) { m in
                Text(m).font(Primer.mono).padding(.horizontal, 8).padding(.vertical, 2)
                    .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.attentionSubtle))
                    .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.attentionMuted))
            }
            Text("→ \(term)").foregroundStyle(Primer.fgMuted)
        }
        .font(Primer.body)
    }
}

struct EntryDetail: View {
    @Environment(AppModel.self) private var model
    let entry: GlossaryEntry
    @State private var note = ""

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 8) {
                    Text(entry.term).font(Primer.title)
                    Menu(entry.kind.title) {
                        ForEach(GlossaryKind.allCases, id: \.self) { k in Button(k.title) { update { $0.kind = k } } }
                    }
                    .menuStyle(.borderlessButton).fixedSize().font(Primer.small)
                    .accessibilityLabel("Kind, \(entry.kind.title)")
                }
                .padding(.bottom, 12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .overlay(alignment: .bottom) { Rectangle().fill(Primer.borderDefault).frame(height: 1) }

                if !entry.misreads.isEmpty { misreads(entry.misreads, term: entry.term) }

                VStack(alignment: .leading, spacing: 8) {
                    Text("On a misread").font(Primer.bodyStrong)
                    Segmented(label: "On a misread", options: [(GlossaryMode.highlight, "Highlight"), (.fixSilently, "Fix silently")],
                              selection: Binding(get: { entry.mode }, set: { m in update { $0.mode = m } }))
                        .fixedSize()
                }

                let mentions = model.mentions(of: entry)
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) { Text("Mentioned in").font(Primer.bodyStrong); Counter(value: mentions.count) }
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
                                .overlay(alignment: .top) { if i > 0 { Rectangle().fill(Primer.borderDefault).frame(height: 1) } }
                            }
                        }
                        .primerBox()
                    }
                }

                VStack(alignment: .leading, spacing: 8) {
                    Text("Note for readers").font(Primer.bodyStrong)
                    TextField("Optional", text: $note).primerField().frame(maxWidth: 420)
                        .onSubmit { update { $0.note = note.isEmpty ? nil : note } }
                        .accessibilityLabel("Note for readers")
                }
            }
            .padding(.horizontal, 24).padding(.vertical, 20)
            .frame(maxWidth: 760, alignment: .leading)
        }
        .onAppear { note = entry.note ?? "" }
        .onDisappear { if note != (entry.note ?? "") { update { $0.note = note.isEmpty ? nil : note } } }
    }

    private func update(_ change: (inout GlossaryEntry) -> Void) {
        var next = entry
        change(&next)
        model.save(next)
    }
}

extension AppModel {
    /// Each corrected misread behind a suggestion, with its page.
    func evidence(for s: GlossarySuggestion) -> [(page: Int, from: String, to: String)] {
        corrections.filter { $0.resolution.suggestsGlossary && $0.final.lowercased() == s.term.lowercased() }.compactMap { c in

            guard let from = [c.mainReading, c.secondReading].compactMap({ $0 }).first(where: { s.misreads.contains($0) }) else { return nil }
            return (page(c.pageID)?.order ?? 0, from, c.final)
        }
    }

    /// Days that mention the term, with the line that does.
    func mentions(of entry: GlossaryEntry) -> [(doc: JournalDocument, line: String)] {
        Glossary(glossary).documents(mentioning: entry, in: days).flatMap { doc in
            doc.entries.filter { $0.text.localizedCaseInsensitiveContains(entry.term) }.map { (doc, $0.text) }
        }
    }
}
