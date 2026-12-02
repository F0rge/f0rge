import AppKit
import NibCore
import SwiftUI

/// The list column: pages to review with their open-doubt counts.
struct ReviewList: View {
    @Environment(AppModel.self) private var model
    @State private var filter = ""

    var body: some View {
        VStack(spacing: 0) {
            TextField("Filter", text: $filter).primerField().padding(12).accessibilityLabel("Filter pages")
            let pages = model.reviewPages.filter { filter.isEmpty || "Page \($0.order) \(model.snippet($0))".localizedCaseInsensitiveContains(filter) }
            if pages.isEmpty {
                StateView(kind: .empty("tray", filter.isEmpty ? "Nothing to review" : "No matches"))
            } else {
                SelectList(label: "Pages to review", items: pages, selection: Binding(get: { model.selectedPageID }, set: { model.select(page: $0) })) { page in
                    let left = model.openCount(page)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            RowTitle(text: "Page \(page.order)")
                            if case .pending? = model.boxStatus(page.id) {
                                ProgressView().controlSize(.mini).accessibilityLabel("Placing boxes")
                            }
                            Spacer()
                            PrimerLabel(text: left > 0 ? "\(left)" : "✓", tone: left > 0 ? .attention : .success)
                                .accessibilityLabel(left > 0 ? "\(left) to check" : "All checked")
                        }
                        Text(model.snippet(page)).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
                    }
                    .foregroundStyle(Primer.fgDefault)
                }
            }
        }
        .background(Primer.canvasDefault)
    }
}

/// The editor: transcript with highlighted doubts and comments. The photo is the trailing pane (`TrailingPane`).
struct ReviewDetail: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if let session = model.session {
                ReviewEditor(session: session)
            } else if let error = model.sessionError {
                StateView(kind: .error(error, retry: nil))
            } else if model.selectedPageID != nil {
                StateView(kind: .loading("Opening page…"))
            } else if let note = model.doneNote {
                VStack(spacing: 12) {
                    Flash(tone: .success, icon: "checkmark.circle", text: note.done)
                    StateView(kind: .empty("checkmark.circle", "All pages reviewed"))
                }.padding(16)
            } else {
                StateView(kind: .empty("tray", "Nothing to review"))
            }
        }
        .background(Primer.canvasDefault)
        .toolbar { ReviewToolbar() }
    }
}

/// Arrows and title at the leading edge; at the trailing edge what is left, Accept All and Done, then the grey
/// group with the shortcuts menu and the photo toggle.
struct ReviewToolbar: ToolbarContent {
    @Environment(AppModel.self) private var model

    var body: some ToolbarContent {
        PageArrows()
        if let session = model.session {
            let left = session.open.count
            ToolbarItem(placement: .primaryAction) {
                Text(left > 0 ? "\(left) left" : "✓")
                    .font(Primer.bodyStrong)
                    .foregroundStyle(left > 0 ? Primer.attentionFg : Primer.successFg)
                    .padding(.horizontal, 4)
                    .accessibilityLabel(left > 0 ? "\(left) left to check" : "All checked")
            }
            .ownBackground()
            if left > 0 {
                ToolbarItem(placement: .primaryAction) {
                    Button("Accept All") { model.acceptAll() }
                        .buttonStyle(PrimerButtonStyle(capsule: true)).help("Accept All ⇧⌘↩")
                }
                .ownBackground()
            }
            ToolbarItem(placement: .primaryAction) {
                Button("Done") { model.done() }
                    .buttonStyle(PrimerButtonStyle(kind: .primary, capsule: true)).help("Done ⌘↩")
            }
            .ownBackground()
        }
        PaneToolbarItems(pane: "Photo", shortcuts: true)
    }
}

/// A small separator, then one grey group: the shortcuts menu (Review) and the trailing pane toggle. Grey, never
/// the accent tint.
struct PaneToolbarItems: ToolbarContent {
    @Environment(AppModel.self) private var model
    var pane: String
    var shortcuts = false

    var body: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Rectangle().fill(Primer.borderDefault).frame(width: 1, height: 16).padding(.horizontal, 4).accessibilityHidden(true)
        }
        .ownBackground()
        ToolbarItemGroup(placement: .primaryAction) {
            if shortcuts { ShortcutsMenu().tint(Primer.fgMuted) }
            Button { model.inspectorShown.toggle() } label: { Image(systemName: "sidebar.trailing") }
                .tint(Primer.fgMuted)
                .help("\(model.inspectorShown ? "Hide" : "Show") \(pane) ⌥⌘I")
                .accessibilityLabel("\(model.inspectorShown ? "Hide" : "Show") \(pane.lowercased())")
        }
    }
}

extension ToolbarContent {
    /// On macOS 26 the item draws its own Primer look instead of sitting in a shared glass capsule; separate items
    /// so groups do not merge into one bubble.
    @ToolbarContentBuilder func ownBackground() -> some ToolbarContent {
        if #available(macOS 26, *) { sharedBackgroundVisibility(.hidden) } else { self }
    }
}

/// Back and forward arrows at the leading edge: previous and next page or day.
struct PageArrows: ToolbarContent {
    @Environment(AppModel.self) private var model
    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .navigation) {
            Button { model.go(-1) } label: { Image(systemName: "chevron.left") }
                .disabled(!model.canGo(-1)).help("Previous ⌘[").accessibilityLabel("Previous")
            Button { model.go(1) } label: { Image(systemName: "chevron.right") }
                .disabled(!model.canGo(1)).help("Next ⌘]").accessibilityLabel("Next")
        }
    }
}

/// Lists every Review command with its shortcut; the same commands are in the menu bar.
struct ShortcutsMenu: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        Menu {
            ReviewMenuItems(model: model, includeAll: true)
        } label: {
            Image(systemName: "keyboard")
        }
        .menuIndicator(.hidden)
        .help("Keyboard Shortcuts")
        .accessibilityLabel("Keyboard shortcuts")
    }
}

struct ReviewEditor: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let note = model.doneNote {
                    Flash(tone: .success, text: note.done, detail: note.next).padding(.bottom, 10)
                }
                ForEach(0...session.parsed.lines.count, id: \.self) { i in
                    ForEach(session.insertLines(before: i)) { d in
                        InsertedLineRow(session: session, doubt: d)
                    }
                    if i < session.parsed.lines.count {
                        TranscriptLine(session: session, index: i)
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 14)
            .padding(.bottom, 120)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// One handwritten line: a plain editable field, or words with highlighted doubts.
struct TranscriptLine: View {
    @Environment(AppModel.self) private var model
    @Bindable var session: ReviewSession
    let index: Int
    @FocusState private var fieldFocused: Bool

    private var line: ParsedLine { session.parsed.lines[index] }

    var body: some View {
        let focused = session.focusedLine == index
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("\(index + 1)").font(Primer.mono).foregroundStyle(Primer.fgMuted).frame(width: 24, alignment: .trailing)
                    .accessibilityHidden(true)
                if line.kind != .heading { mark }
                if session.editingLine == index {
                    field
                } else {
                    WordsRow(session: session, line: index, font: line.kind == .heading ? Primer.heading : Primer.transcript)
                }
                if focused {
                    Button { model.startComment() } label: { Image(systemName: "plus") }
                        .buttonStyle(.primerInvisible)
                        .help("Add note ⇧⌘K")
                        .accessibilityLabel("Add note")
                }
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(focused ? Primer.canvasSubtle : .clear))
            .padding(.horizontal, -6)
            .padding(.top, line.kind == .heading && index > 0 ? 14 : 0)

            ForEach(model.comments(page: session.page.id, line: index)) { c in
                VStack(alignment: .leading, spacing: 0) {
                    Text("My note").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    Text(c.text).font(Primer.body).foregroundStyle(Primer.fgDefault)
                }
                .padding(.vertical, 2).padding(.horizontal, 10)
                .overlay(alignment: .leading) { Rectangle().fill(Primer.borderDefault).frame(width: 2) }
                .frame(maxWidth: 560, alignment: .leading)
                .padding(.leading, 52).padding(.top, 2).padding(.bottom, 8)
                .accessibilityElement(children: .combine)
            }

            if session.commentingLine == index {
                VStack(alignment: .leading, spacing: 4) {
                    NoteTextEditor(text: $session.commentDraft, save: model.saveComment, cancel: cancelNote)
                    HStack {
                        Button("Save ⌘↩", action: model.saveComment).buttonStyle(.primerPrimary)
                            .disabled(session.commentDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        Button("Cancel", action: cancelNote).buttonStyle(.primer)
                    }
                }
                .frame(maxWidth: 560)
                .padding(.leading, 52).padding(.top, 4).padding(.bottom, 8)
            }
        }
    }

    private func cancelNote() {
        session.commentingLine = nil
        session.commentDraft = ""
    }

    @ViewBuilder private var mark: some View {
        if let d = session.markDoubt(line: index), session.isOpen(d) {
            DoubtWord(session: session, doubt: d, isMark: true).frame(minWidth: 18, alignment: .leading)
        } else {
            Text(session.marksText(index)).font(Primer.signifier).foregroundStyle(Primer.fgMuted).frame(width: 18, alignment: .leading)
                .accessibilityLabel(model.profile.signifier(for: session.marksText(index))?.name ?? session.marksText(index))
        }
    }

    private var field: some View {
        TextField("", text: Binding(get: { session.lineText(index) }, set: { session.edits[index] = $0 }))
            .textFieldStyle(.plain)
            .font(line.kind == .heading ? Primer.heading : Primer.transcript)
            .foregroundStyle(Primer.fgDefault)
            .padding(.vertical, 3)
            .focused($fieldFocused)
            .onAppear { fieldFocused = true }
            .onChange(of: fieldFocused) { _, now in
                if now {
                    session.focusedLine = index
                    session.selected = nil
                    session.word = nil
                } else {
                    model.commitLineEdit(index)
                    if session.focusedLine == index { session.focusedLine = nil }
                    if session.editingLine == index { session.editingLine = nil }
                }
            }
            .onSubmit { fieldFocused = false }
            .onExitCommand { fieldFocused = false }
            .accessibilityLabel("Line \(index + 1)")
    }

    /// `[?]` with a dashed grey underline, as in Days.
    static func styled(_ text: String) -> AttributedString {
        var s = AttributedString(text)
        var search = s.startIndex
        while let r = s[search...].range(of: Token.unreadable) {
            s[r].underlineStyle = Text.LineStyle(pattern: .dash, color: Primer.fgMuted)
            search = r.upperBound
        }
        return s
    }
}

/// A line's words: open doubts highlighted, every other word opens its word box (any word can be fixed, beside the
/// line's doubts), the gap between two words inserts one, and double-click edits the whole line.
struct WordsRow: View {
    let session: ReviewSession
    let line: Int
    let font: Font

    var body: some View {
        let words = session.shownWords(line: line)
        // One item per plain word, one per open doubt (its words share one highlight).
        let starts = words.indices.filter { i in i == 0 || words[i].doubt == nil || words[i].doubt?.id != words[i - 1].doubt?.id }
        FlowLayout(spacing: 0) {
            ForEach(Array(starts.enumerated()), id: \.element) { n, i in
                // Each item carries the gap after it, so a wrapped row starts flush.
                let next = n + 1 < starts.count ? starts[n + 1] : words.count
                HStack(spacing: 0) {
                    if let d = words[i].doubt {
                        DoubtWord(session: session, doubt: d)
                    } else {
                        PlainWord(session: session, line: line, index: i, text: words[i].text, font: font)
                    }
                    InsertGap(session: session, line: line, index: next, after: words[next - 1].text.isEmpty ? nil : words[next - 1].text)
                }
            }
            if words.isEmpty { InsertGap(session: session, line: line, index: 0, after: nil) }
        }
        .padding(.vertical, 3)
        .frame(minHeight: 24, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Line \(line + 1)")
    }
}

/// A word nobody flagged: faint underline on hover; click opens its word box, double-click edits the line.
struct PlainWord: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    let line: Int
    let index: Int
    let text: String
    let font: Font
    @State private var hover = false

    var body: some View {
        let target = session.word.map { $0.line == line && $0.index == index && !$0.insert } ?? false
        Button {
            // The second click of a double-click: edit the line instead.
            if NSApp.currentEvent?.clickCount ?? 1 > 1 { return editLine() }
            model.openWord(line: line, index: index)
        } label: {
            Text(TranscriptLine.styled(text))
                .font(font)
                .foregroundStyle(Primer.fgDefault)
                .underline(hover && text != Token.unreadable, color: Primer.fgMuted.opacity(0.5))
                // No padding: the gaps keep the spacing of a plain sentence.
                .background(RoundedRectangle(cornerRadius: 3).fill(target ? Primer.accentSubtle : .clear).padding(.horizontal, -2))
                .contentShape(Rectangle())
                .popover(isPresented: Binding(get: { session.word.map { $0.line == line && $0.index == index && !$0.insert } ?? false },
                                              set: { if !$0, target { model.closeWord() } }),
                         attachmentAnchor: .rect(.bounds), arrowEdge: .bottom) {
                    WordPopover(session: session)
                }
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .help("Click to fix, double-click to edit the line")
        .accessibilityLabel("Edit \(text)")
        .accessibilityAction(named: "Edit Line") { editLine() }
    }

    /// Whole-line editing is for lines with nothing left to check: an edit wins over the line's doubts.
    private func editLine() {
        guard session.openDoubts(line: line).isEmpty else { return model.openWord(line: line, index: index) }
        model.closeWord()
        session.editingLine = line
    }
}

/// The gap between two words: an accent "+" on hover; click opens an empty word box to insert a word there.
struct InsertGap: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    let line: Int
    let index: Int
    let after: String?
    @State private var hover = false

    var body: some View {
        let target = session.word.map { $0.line == line && $0.index == index && $0.insert } ?? false
        Button { model.openWord(line: line, index: index, insert: true) } label: {
            Color.clear
                .frame(width: 4, height: 20)
                .overlay {
                    if hover || target {
                        Image(systemName: "plus")
                            .font(.system(size: 8, weight: .bold))
                            .foregroundStyle(Primer.fgOnEmphasis)
                            .frame(width: 13, height: 13)
                            .background(Circle().fill(Primer.accentFg))
                            .fixedSize()
                    }
                }
                .contentShape(Rectangle())
                .popover(isPresented: Binding(get: { target }, set: { if !$0, target { model.closeWord() } }),
                         attachmentAnchor: .rect(.bounds), arrowEdge: .bottom) {
                    WordPopover(session: session)
                }
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .zIndex(hover ? 1 : 0)
        .help("Insert Word")
        .accessibilityLabel(after.map { "Insert word after \($0)" } ?? "Insert word")
    }
}

/// A line the second reader saw and the main reader did not.
struct InsertedLineRow: View {
    let session: ReviewSession
    let doubt: ReviewDoubt
    var body: some View {
        if session.isOpen(doubt) {
            HStack(spacing: 8) {
                Text("+").font(Primer.mono).foregroundStyle(Primer.fgMuted).frame(width: 24, alignment: .trailing)
                DoubtWord(session: session, doubt: doubt)
            }
            .padding(.vertical, 2)
        }
    }
}

/// A highlighted word; clicking opens the word box anchored to it.
struct DoubtWord: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    let doubt: ReviewDoubt
    var isMark = false

    var body: some View {
        let on = session.selected == doubt.id
        Button { model.pick(doubt) } label: {
            Text(display)
                .font(isMark ? Primer.signifier : Primer.transcript)
                .foregroundStyle(Primer.fgDefault)
                .padding(.horizontal, 2)
                .frame(minWidth: isMark ? 16 : 12)
                .background(UnevenRoundedRectangle(topLeadingRadius: 3, topTrailingRadius: 3).fill(on ? Primer.attentionStrong : Primer.attentionSubtle))
                .overlay(alignment: .bottom) { Rectangle().fill(Primer.attentionFg).frame(height: 2) }
                .overlay { if on { RoundedRectangle(cornerRadius: 3).stroke(Primer.accentFg, lineWidth: 2).padding(-2) } }
                .contentShape(Rectangle())
                // On the word itself, so the arrow points at it: below a word, to the right of a
                // line-start mark (centred below a mark it would spill over the page list).
                .popover(isPresented: Binding(get: { session.selected == doubt.id },
                                              set: { if !$0, session.selected == doubt.id { session.selected = nil } }),
                         attachmentAnchor: .rect(.bounds), arrowEdge: isMark ? .trailing : .bottom) {
                    DoubtPopover(session: session, doubt: doubt)
                }
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Check \(doubt.main.isEmpty ? "missing words" : doubt.main)")
        .accessibilityHint(doubt.second.map { "Other reading: \($0)" } ?? "Unclear")
    }

    private var display: String {
        if !doubt.main.isEmpty { return doubt.main }
        return doubt.kind == .insertLine ? "missing line" : "…"
    }
}

/// The word box: position, the word to edit, Accept, and the other reading.
struct DoubtPopover: View {
    @Environment(AppModel.self) private var model
    @Bindable var session: ReviewSession
    let doubt: ReviewDoubt
    @FocusState private var focused: Bool

    var body: some View {
        let (n, total) = session.position(doubt)
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 2) {
                Text("\(n) of \(total)").font(Primer.small).foregroundStyle(Primer.fgMuted)
                Spacer()
                Button { model.moveSelection(-1) } label: { Image(systemName: "chevron.left").font(.system(size: 11, weight: .semibold)) }
                    .buttonStyle(.primerInvisible).help("Previous Word ⇧⇥").accessibilityLabel("Previous word")
                Button { model.moveSelection(1) } label: { Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)) }
                    .buttonStyle(.primerInvisible).help("Next Word ⇥").accessibilityLabel("Next word")
            }
            .padding(.horizontal, 2)
            HStack(spacing: 6) {
                TextField("Word", text: $session.draft)
                    .primerField(focused: true)
                    .focused($focused)
                    .onSubmit { model.acceptDraft() }
                    .onKeyPress(.tab, phases: .down) { press in
                        model.moveSelection(press.modifiers.contains(.shift) ? -1 : 1)
                        return .handled
                    }
                    .onKeyPress(.return, phases: .down) { press in
                        guard press.modifiers.contains(.option) else { return .ignored }
                        model.acceptSecond()
                        return .handled
                    }
                    .accessibilityLabel("Word")
                Button { model.acceptDraft() } label: {
                    HStack(spacing: 4) { Text("Accept"); Text("↩").opacity(0.85) }
                }
                .buttonStyle(PrimerButtonStyle(kind: .primary, height: 30))
                if doubt.kind != .mark { CantReadButton() }
            }
            if let second = doubt.second {
                option(second.isEmpty ? "—" : second, detail: [doubt.secondLabel, "⌥↩"].compactMap { $0 }.joined(separator: "  ")) { model.acceptSecond() }
                    .accessibilityLabel(second.isEmpty ? "Remove the word, \(doubt.secondLabel ?? "")" : "Use \(second), \(doubt.secondLabel ?? "other reading")")
            }
            if doubt.offersNewSignifier {
                option("New Signifier…", detail: doubt.second == nil ? "⌥↩" : nil) { model.newSignifierFromUnknown() }
            }
            if doubt.kind == .mark {
                option("Can't Read", detail: "⌘.") { model.markUnreadable() }
                    .keyboardShortcut(".", modifiers: .command)
            }
        }
        .padding(8)
        .frame(width: doubt.kind == .mark ? 290 : 360)
        .onAppear { focused = true }
    }

    /// A row under the field: the other reading, or New Signifier.
    private func option(_ text: String, detail: String?, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Text(text).foregroundStyle(Primer.fgDefault)
                Spacer()
                if let detail { Text(detail).font(Primer.small).foregroundStyle(Primer.fgMuted) }
            }
            .font(Primer.body)
            .padding(.horizontal, 8)
            .frame(height: 30)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.canvasSubtle))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// The word box of a word nobody flagged (or an insertion): the word to edit and Accept.
struct WordPopover: View {
    @Environment(AppModel.self) private var model
    @Bindable var session: ReviewSession
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 6) {
            TextField(session.word?.insert == true ? "New word" : "Word", text: $session.draft)
                .primerField(focused: true)
                .focused($focused)
                .onSubmit { model.acceptDraft() }
                .accessibilityLabel(session.word?.insert == true ? "New word" : "Word")
            Button { model.acceptDraft() } label: {
                HStack(spacing: 4) { Text("Accept"); Text("↩").opacity(0.85) }
            }
            .buttonStyle(PrimerButtonStyle(kind: .primary, height: 30))
            CantReadButton()
        }
        .padding(8)
        .frame(width: 360)
        .onAppear { focused = true }
    }
}

/// ⌘. in a word box: the word becomes `[?]`.
struct CantReadButton: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        Button("Can't Read") { model.markUnreadable() }
            .buttonStyle(PrimerButtonStyle(height: 30))
            .keyboardShortcut(".", modifiers: .command)
            .help("Can't Read ⌘.")
    }
}

/// The page photo with a box over each open doubt the model grounded, and a magnified view of the selected one.
struct PhotoInspector: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    @State private var loaded: (request: PhotoRequest, image: NSImage?)?

    private struct PhotoRequest: Equatable {
        let id: PageID
        let url: URL?
    }

    private enum Magnification {
        case locating
        case crop(NormalizedRect, subject: String, outline: Bool)
    }

    private var magnification: Magnification? {
        if let doubt = session.selectedDoubt, let box = doubt.box {
            return .crop(box, subject: doubt.main, outline: true)
        }
        guard let word = session.word else { return nil }
        if session.findingWord { return .locating }
        if let box = session.wordRect { return .crop(box, subject: word.text, outline: true) }
        // The fallback locates the line, so it never outlines a word.
        return model.lineCrop(page: session.page.id, line: word.line).map {
            .crop($0, subject: "Line \(word.line + 1)", outline: false)
        }
    }

    var body: some View {
        let request = PhotoRequest(id: session.page.id, url: session.imageURL)
        Group {
            if let loaded, loaded.request == request {
                if let image = loaded.image {
                    GeometryReader { geo in photoAndMagnifier(image, in: geo.size) }
                        .padding(ReviewPhotoAspect.padding)
                        .preference(key: ReviewPhotoAspectKey.self,
                                    value: ReviewPhotoAspect(pageID: request.id, ratio: image.size.width / image.size.height))
                } else {
                    StateView(kind: .error("Couldn’t load the page photo.", retry: nil))
                }
            } else if session.imageURL == nil {
                StateView(kind: .empty("photo", "No photo"))
            } else {
                StateView(kind: .loading("Loading photo…"))
            }
        }
        .background(Primer.canvasDefault)
        .task(id: request) {
            // Full resolution, for the zoom; decoded off the main actor.
            guard let url = request.url else { return }
            let image = await Task.detached { try? PageImaging.load(url) }.value
            guard !Task.isCancelled else { return }
            loaded = (request, image.map { NSImage(cgImage: $0, size: .zero) })
        }
    }

    private func photoAndMagnifier(_ image: NSImage, in size: CGSize) -> some View {
        let magnification = magnification
        let closeHeight = min(size.height * 0.15, 78)
        let contextHeight = min(size.height * 0.20, 104)
        let reservedHeight = magnification == nil ? 0 : closeHeight + contextHeight + Zoom.spacing + 12
        let ratio = image.size.width / image.size.height
        let width = min(size.width, max(0, size.height - reservedHeight) * ratio)

        return VStack(spacing: 12) {
            if let magnification {
                switch magnification {
                case .locating:
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.small)
                        Text("Finding on page…").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: closeHeight + contextHeight + Zoom.spacing)
                    .background(Primer.canvasSubtle, in: RoundedRectangle(cornerRadius: Primer.radius))
                case let .crop(box, subject, outline):
                    Zoom(image: image, box: box, outline: outline, subject: subject,
                         closeHeight: closeHeight, contextHeight: contextHeight)
                }
            }
            Image(nsImage: image)
                .resizable()
                .frame(width: width, height: width / ratio)
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay { boxes(in: CGSize(width: width, height: width / ratio)) }
                .accessibilityLabel("Photo of page \(session.page.order)")
                .overlay(alignment: .bottomLeading) {
                    // Bottom-left, clear of the word boxes.
                    let drawn = session.open.compactMap(\.box) + (session.word == nil ? [] : [session.wordRect].compactMap { $0 })
                    if !drawn.contains(where: { $0.x < 0.6 && $0.y + $0.height > 0.88 }) {
                        BoxStatusChip(status: model.boxStatus(session.page.id)).padding(10)
                    }
                }
        }
        .frame(width: size.width, height: size.height, alignment: .top)
    }

    private func boxes(in size: CGSize) -> some View {
        ZStack(alignment: .topLeading) {
            ForEach(session.open) { d in
                if let r = d.box {
                    let on = session.selected == d.id
                    Button { if !on { model.pick(d) } } label: { BoxShape(on: on) }
                        .buttonStyle(.plain)
                        .frame(width: r.width * size.width, height: r.height * size.height)
                        .position(x: (r.x + r.width / 2) * size.width, y: (r.y + r.height / 2) * size.height)
                        .accessibilityLabel(d.kind == .mark ? "Show mark \(d.main)" : "Show \(d.main)")
                }
            }
            if session.word != nil, let r = session.wordRect {
                BoxShape(on: true)
                    .frame(width: r.width * size.width, height: r.height * size.height)
                    .position(x: (r.x + r.width / 2) * size.width, y: (r.y + r.height / 2) * size.height)
                    .accessibilityHidden(true)
            }
        }
        .frame(width: size.width, height: size.height)
    }
}

/// Where the page's word boxes stand, on the photo: placing (with how many of its words are done), waiting for Ollama,
/// or none found (fades after 3 s). Nothing once done, Off or when the model is missing (Settings explains that).
struct BoxStatusChip: View {
    let status: BoxStatus?
    @State private var faded = false

    var body: some View {
        VStack {
            switch status {
            case let .pending(done, total)?: chip(total > 0 ? "Placing boxes · \(done) of \(total)" : "Placing boxes", spinner: true)
            case .waitingForOllama?: chip("Waiting for Ollama")
            case .failed? where !faded: chip("No boxes for this page").transition(.opacity)
            default: EmptyView()
            }
        }
        .task(id: status) {
            faded = false
            guard status == .failed else { return }
            try? await Task.sleep(for: .seconds(3))
            withAnimation(.easeOut(duration: 0.4)) { faded = true }
        }
    }

    private func chip(_ text: String, spinner: Bool = false) -> some View {
        HStack(spacing: 6) {
            if spinner { ProgressView().controlSize(.mini) }
            Text(text).font(Primer.small).foregroundStyle(Primer.fgMuted).monospacedDigit()
        }
        .padding(.horizontal, 8)
        .frame(height: 22)
        .background(Capsule().fill(Primer.canvasDefault.opacity(0.92)))
        .overlay(Capsule().strokeBorder(Primer.borderDefault))
        .accessibilityElement(children: .combine)
    }
}

/// A grounded box on the photo: amber, or accent while its word is open.
struct BoxShape: View {
    let on: Bool
    var body: some View {
        RoundedRectangle(cornerRadius: 3)
            .fill(on ? Primer.accentFg.opacity(0.15) : Primer.attentionSubtle.opacity(0.35))
            .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(on ? Primer.accentFg : Primer.attentionFg, lineWidth: 2))
    }
}

/// Two crops of the same selection, with a tighter word view and the lines around it visible together.
struct Zoom: View {
    static let spacing: CGFloat = 7
    let image: NSImage
    let box: NormalizedRect
    var outline = true
    var subject: String? = nil
    var closeHeight: CGFloat = 78
    var contextHeight: CGFloat = 104

    var body: some View {
        VStack(spacing: Self.spacing) {
            row("Close", height: closeHeight, context: false)
            row("Context", height: contextHeight, context: true)
        }
    }

    private func row(_ title: String, height: CGFloat, context: Bool) -> some View {
        let outlineShape = RoundedRectangle(cornerRadius: Primer.radius)
        return HStack(spacing: 0) {
            Text(title).font(Primer.small).foregroundStyle(Primer.fgMuted)
                .padding(.leading, 9)
                .frame(width: 63, alignment: .leading)
            GeometryReader { geo in crop(in: geo.size, context: context) }
        }
        .frame(height: height)
        .background(Primer.canvasSubtle)
        .clipShape(outlineShape)
        .overlay(outlineShape.strokeBorder(Primer.borderDefault))
        // The large image inside the crop must not intercept clicks on a word below it.
        .allowsHitTesting(false)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([title, subject].compactMap { $0 }.joined(separator: ", "))
        .accessibilityAddTraits(.isImage)
    }

    private func crop(in size: CGSize, context: Bool) -> some View {
        let source = image.size
        let target = CGRect(x: box.x * source.width, y: box.y * source.height,
                            width: box.width * source.width, height: box.height * source.height)
            .intersection(CGRect(origin: .zero, size: source))
        return Color.clear.overlay(alignment: .topLeading) {
            if !target.isEmpty, size.width > 0, size.height > 0 {
                let close = min(max(1, size.width - 24) / max(target.width, 1),
                                max(1, size.height - 20) / max(target.height, 1), 3)
                let scale = context ? min(close * 0.55, size.width / (source.width * 0.60),
                                          size.height / max(target.height * 3.4, source.height * 0.11)) : close
                let drawn = CGSize(width: source.width * scale, height: source.height * scale)
                let x = origin(focus: target.midX * scale, length: drawn.width, viewport: size.width)
                let y = origin(focus: target.midY * scale, length: drawn.height, viewport: size.height)
                ZStack(alignment: .topLeading) {
                    Image(nsImage: image).resizable().frame(width: drawn.width, height: drawn.height)
                        .offset(x: x, y: y)
                    if outline {
                        RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.accentFg, lineWidth: 2)
                            .frame(width: target.width * scale + 8, height: target.height * scale + 8)
                            .offset(x: x + target.minX * scale - 4, y: y + target.minY * scale - 4)
                    }
                }
            }
        }
        .clipped()
    }

    private func origin(focus: CGFloat, length: CGFloat, viewport: CGFloat) -> CGFloat {
        if length < viewport { return (viewport - length) / 2 }
        return (viewport / 2 - focus).clamped(to: (viewport - length)...0)
    }
}
