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
    @FocusState private var commentFocused: Bool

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
                    Button { model.startComment() } label: { Image(systemName: "text.bubble") }
                        .buttonStyle(.primerInvisible)
                        .help("Add Comment ⇧⌘K")
                        .accessibilityLabel("Add comment")
                }
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(focused ? Primer.canvasSubtle : .clear))
            .padding(.horizontal, -6)
            .padding(.top, line.kind == .heading && index > 0 ? 14 : 0)

            ForEach(model.comments(page: session.page.id, line: index)) { c in
                VStack(alignment: .leading, spacing: 0) {
                    Text(c.createdAt, format: .relative(presentation: .named)).font(Primer.small).foregroundStyle(Primer.fgMuted)
                    Text(c.text).font(Primer.body).foregroundStyle(Primer.fgDefault)
                }
                .padding(.vertical, 2).padding(.horizontal, 10)
                .overlay(alignment: .leading) { Rectangle().fill(Primer.borderDefault).frame(width: 2) }
                .frame(maxWidth: 560, alignment: .leading)
                .padding(.leading, 52).padding(.top, 2).padding(.bottom, 8)
                .accessibilityElement(children: .combine)
                .accessibilityLabel("Comment: \(c.text)")
            }

            if session.commentingLine == index {
                VStack(alignment: .leading, spacing: 4) {
                    TextField("Add a comment", text: $session.commentDraft, axis: .vertical)
                        .lineLimit(2...6)
                        .padding(.vertical, 6)
                        .primerField(focused: true)
                        .focused($commentFocused)
                        .onExitCommand { session.commentingLine = nil; session.commentDraft = "" }
                        .accessibilityLabel("Comment")
                    Text("⌘↩ save · esc cancel").font(Primer.small).foregroundStyle(Primer.fgMuted)
                }
                .frame(maxWidth: 560)
                .padding(.leading, 52).padding(.top, 4).padding(.bottom, 8)
                .onAppear { commentFocused = true }
            }
        }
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
    @State private var image: NSImage?

    var body: some View {
        ScrollView {
            VStack(spacing: 12) {
                if let image {
                    if let d = session.selectedDoubt, let box = d.box {
                        Zoom(image: image, box: box).accessibilityLabel("Magnified: \(d.main)")
                    } else if let word = session.word {
                        if session.findingWord {
                            ZoomFrame {
                                HStack(spacing: 6) {
                                    ProgressView().controlSize(.small)
                                    Text("Finding on page…").font(Primer.small).foregroundStyle(Primer.fgMuted)
                                }
                            }
                        } else if let box = session.wordRect {
                            Zoom(image: image, box: box).accessibilityLabel("Magnified: \(word.text)")
                        } else if let crop = model.lineCrop(page: session.page.id, line: word.line) {
                            // The line, not a claim where the word is: no outline.
                            Zoom(image: image, box: crop, outline: false).accessibilityLabel("Magnified: line \(word.line + 1)")
                        }
                    }
                    Image(nsImage: image)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                        .clipShape(RoundedRectangle(cornerRadius: 10))
                        .overlay { GeometryReader { geo in boxes(in: geo.size) } }
                        .accessibilityLabel("Photo of page \(session.page.order)")
                        .overlay(alignment: .bottomLeading) {
                            // Bottom-left, and never over a box.
                            let drawn = session.open.compactMap(\.box) + (session.word == nil ? [] : [session.wordRect].compactMap { $0 })
                            if !drawn.contains(where: { $0.x < 0.6 && $0.y + $0.height > 0.88 }) {
                                BoxStatusChip(status: model.boxStatus(session.page.id)).padding(10)
                            }
                        }
                } else if session.imageURL == nil {
                    StateView(kind: .empty("photo", "No photo"))
                } else {
                    StateView(kind: .loading("Loading photo…"))
                }
            }
            .padding(16)
        }
        .background(Primer.canvasDefault)
        .task(id: session.page.id) {
            // Full resolution, for the zoom; decoded off the main actor.
            let url = session.imageURL
            image = await Task.detached { url.flatMap { try? PageImaging.load($0) }.map { NSImage(cgImage: $0, size: .zero) } }.value
        }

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

/// A crop of the page around the selected word, magnified, with the word outlined (or a line's crop, not outlined).
struct Zoom: View {
    let image: NSImage
    let box: NormalizedRect
    var outline = true

    var body: some View {
        ZoomFrame {
            Color.clear
            .overlay {
                GeometryReader { geo in
                    let zw = geo.size.width, zh = geo.size.height
                    let w = image.size.width, h = image.size.height
                    let bw = box.width * w, bh = box.height * h
                    let k = min((zw - 50) / max(bw, 1), (zh - 50) / max(bh, 1), 3)
                    let cx = (box.x * w + bw / 2) * k, cy = (box.y * h + bh / 2) * k
                    ZStack(alignment: .topLeading) {
                        Image(nsImage: image).resizable().frame(width: w * k, height: h * k)
                            .offset(x: zw / 2 - cx, y: zh / 2 - cy)
                        if outline {
                            RoundedRectangle(cornerRadius: 6).strokeBorder(Primer.accentFg, lineWidth: 2)
                                .frame(width: bw * k + 12, height: bh * k + 12)
                                .offset(x: zw / 2 - bw * k / 2 - 6, y: zh / 2 - bh * k / 2 - 6)
                        }
                    }
                    .frame(width: zw, height: zh, alignment: .topLeading)
                }
            }
            // The magnified photo extends far past the clip; it must not take clicks meant for the photo's word boxes.
            .allowsHitTesting(false)
            .accessibilityElement(children: .ignore)
            .accessibilityAddTraits(.isImage)
        }
    }
}

/// The zoom strip's frame above the photo: the magnified word, or what stands in for it.
struct ZoomFrame<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        Color.clear
            .aspectRatio(1 / 0.57, contentMode: .fit)
            .overlay { content }
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .background(RoundedRectangle(cornerRadius: 10).fill(Primer.canvasSubtle))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Primer.borderDefault))
    }
}
