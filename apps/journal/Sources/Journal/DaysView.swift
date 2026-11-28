import AppKit
import JournalCore
import SwiftUI

struct DayList: View {
    @Environment(AppModel.self) private var model
    @State private var search = ""

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            TextField("Search", text: $search).primerField().padding(12).accessibilityLabel("Search days")
            let days = model.dayList.filter { search.isEmpty || $0.text.localizedCaseInsensitiveContains(search) || DayFormat.title($0).localizedCaseInsensitiveContains(search) }
            if days.isEmpty {
                StateView(kind: .empty("calendar", search.isEmpty ? "No days yet" : "No matches"))
            } else {
                SelectList(label: "Days", items: days, selection: $model.selectedDayID) { doc in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            RowTitle(text: DayFormat.title(doc))
                            if !model.comments(for: doc).isEmpty {
                                Image(systemName: "text.bubble").font(.system(size: 10)).foregroundStyle(Primer.fgMuted).accessibilityLabel("Has comments")
                            }
                        }
                        Text(doc.entries.first?.text ?? "").font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
                    }
                    .foregroundStyle(Primer.fgDefault)
                }
            }
        }
        .background(Primer.canvasDefault)
    }
}

struct DayDetail: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        let doc = model.days.first { $0.id == model.selectedDayID }
        Group {
            if let doc {
                DayText(doc: doc)
            } else {
                StateView(kind: .empty("calendar", model.days.isEmpty ? "Reviewed pages become days" : "No day selected"))
            }
        }
        .background(Primer.canvasDefault)
        .navigationTitle(doc.map { DayFormat.title($0, long: true) } ?? "Days")
        .navigationSubtitle(doc.map { model.pagesLabel($0) } ?? "")
        .toolbar {
            PageArrows()
            ToolbarItemGroup(placement: .primaryAction) {
                if let doc {
                    Button("Edit") { if let id = doc.pageIDs.first { model.edit(page: id) } }.buttonStyle(.primer)
                    Menu("Export") {
                        Button("Markdown…") { Exporter.markdown([doc], profile: model.profile, name: DayFormat.title(doc)) }
                        Button("PDF…") { Exporter.pdf([doc], profile: model.profile, name: DayFormat.title(doc)) }
                    }
                    .fixedSize()
                }
                Button { model.inspectorShown.toggle() } label: { Image(systemName: "sidebar.trailing") }
                    .help("Show Comments ⌥⌘I").accessibilityLabel(model.inspectorShown ? "Hide comments" : "Show comments")
            }
        }
        .inspector(isPresented: $model.inspectorShown) {
            Group {
                if let doc { DayComments(doc: doc) } else { Primer.canvasDefault }
            }
            .inspectorColumnWidth(min: 220, ideal: 280, max: 440)
        }
    }
}

/// The day's entries with signifiers, done tasks struck through and glossary terms linked.
struct DayText: View {
    @Environment(AppModel.self) private var model
    let doc: JournalDocument

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(doc.entries.enumerated()), id: \.offset) { _, entry in
                    let done = entry.signifier.flatMap { model.profile.signifier(for: $0)?.meaning } == .task(.done)
                    HStack(alignment: .firstTextBaseline, spacing: 0) {
                        Text((entry.modifiers + [entry.signifier ?? ""]).joined(separator: " "))
                            .font(Primer.signifier).foregroundStyle(Primer.fgMuted).frame(minWidth: 20, alignment: .leading)
                        Text(linked(entry.text, done: done)).font(Primer.transcript).foregroundStyle(done ? Primer.fgMuted : Primer.fgDefault)
                            .textSelection(.enabled)
                    }
                    .lineSpacing(5)
                    .accessibilityElement(children: .combine)
                }
                HStack(spacing: 8) {
                    ForEach(doc.pageIDs, id: \.self) { id in
                        if let page = model.page(id) {
                            Button { model.edit(page: id) } label: { PageThumbnail(url: model.imageURL(page)) }
                                .buttonStyle(.plain)
                                .accessibilityLabel("Photo of page \(page.order)")
                        }
                    }
                }
                .padding(.top, 20)
            }
            .padding(.horizontal, 24).padding(.vertical, 16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .environment(\.openURL, OpenURLAction { url in
            if url.scheme == "journal-glossary", let id = UUID(uuidString: url.host() ?? "") { model.openGlossary(id); return .handled }
            return .systemAction
        })
    }

    private func linked(_ text: String, done: Bool) -> AttributedString {
        var s = AttributedString(text)
        if done { s.strikethroughStyle = .single }
        for entry in model.glossary where entry.kind != .quirk {
            var search = s.startIndex
            while let r = s[search...].range(of: entry.term, options: .caseInsensitive) {
                let before = r.lowerBound == s.startIndex ? nil : s.characters[s.characters.index(before: r.lowerBound)]
                let after = r.upperBound == s.endIndex ? nil : s.characters[r.upperBound]
                if !(before?.isLetter ?? false), !(after?.isLetter ?? false) {
                    s[r].link = URL(string: "journal-glossary://\(entry.id.uuidString)")
                    s[r].foregroundColor = Primer.accentFg
                }
                search = r.upperBound
            }
        }
        return s
    }
}

/// A page photo 120pt wide, decoded small and off the main actor.
struct PageThumbnail: View {
    let url: URL?
    @State private var image: NSImage?

    var body: some View {
        Group {
            if let image {
                Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
            } else {
                Primer.canvasSubtle.aspectRatio(0.7, contentMode: .fit)
            }
        }
        .frame(width: 120)
        .clipShape(RoundedRectangle(cornerRadius: Primer.radius))
        .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.borderDefault))
        .task(id: url) {
            let url = url
            image = await Task.detached { url.flatMap { try? PageImaging.load($0, maxEdge: 360) }.map { NSImage(cgImage: $0, size: .zero) } }.value
        }
    }
}

/// Comments on the day and on its lines, plus a field for a new day comment.

struct DayComments: View {
    @Environment(AppModel.self) private var model
    let doc: JournalDocument
    @State private var draft = ""

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                let comments = model.comments(for: doc)
                if comments.isEmpty {
                    Text("No comments").font(Primer.small).foregroundStyle(Primer.fgMuted)
                }
                ForEach(comments) { c in
                    VStack(alignment: .leading, spacing: 0) {
                        Text(label(c)).font(Primer.small).foregroundStyle(Primer.fgMuted)
                        Text(c.text).font(Primer.body).foregroundStyle(Primer.fgDefault).textSelection(.enabled)
                    }
                    .padding(.vertical, 2).padding(.horizontal, 10)
                    .overlay(alignment: .leading) { Rectangle().fill(Primer.borderDefault).frame(width: 2) }
                    .accessibilityElement(children: .combine)
                }
                if case .day = doc.kind {
                    TextField("Add a comment", text: $draft, axis: .vertical)
                        .lineLimit(3...8)
                        .padding(.vertical, 6)
                        .primerField()
                        .accessibilityLabel("Comment on this day")
                    HStack {
                        Spacer()
                        Button("Comment") { save() }.buttonStyle(.primer)
                            .keyboardShortcut(.return, modifiers: .command)
                            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Primer.canvasDefault)
    }

    private func label(_ c: Comment) -> String {
        let when = c.createdAt.formatted(.relative(presentation: .named))
        if case let .line(_, line) = c.anchor { return "Line \(line + 1) · \(when)" }
        return when
    }

    private func save() {
        guard case let .day(date) = doc.kind else { return }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        model.addComment(Comment(anchor: .day(date), text: text))
        draft = ""
    }
}

extension AppModel {
    func pagesLabel(_ doc: JournalDocument) -> String {
        let numbers = doc.pageIDs.compactMap { page($0)?.order }
        return numbers.count == 1 ? "Page \(numbers[0])" : "Pages " + numbers.map(String.init).joined(separator: ", ")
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
