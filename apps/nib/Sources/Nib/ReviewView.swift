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
            let pages = model.reviewPages.filter { filter.isEmpty || "Page \(model.pageNumber($0)) \(model.snippet($0))".localizedCaseInsensitiveContains(filter) }
            if pages.isEmpty {
                StateView(kind: .empty("tray", filter.isEmpty ? "Nothing to review" : "No matches"))
            } else {
                SelectList(label: "Pages to review", items: pages, selection: Binding(get: { model.selectedPageID }, set: { model.select(page: $0) })) { page in
                    let left = model.openCount(page)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            RowTitle(text: "Page \(model.pageNumber(page))")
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
                    .contentShape(Rectangle())
                    .contextMenu { PageActions(model: model, page: page) }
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
                Button(session.commentingLine == nil ? "Done" : "Save Note") { model.done() }
                    .buttonStyle(PrimerButtonStyle(kind: .primary, capsule: true))
                    .disabled(!session.canFinishOrSaveNote)
                    .help(session.canFinishOrSaveNote ? "⌘↩" : "Check the remaining highlights or choose Accept All to finish.")
            }
            .ownBackground()
        }
        PaneToolbarItems(pane: "Photo", shortcuts: true)
    }
}

/// A small separator, then one grey group: the shortcuts menu (Review), the page strip toggle (Days) and the trailing
/// pane toggle. Grey, never the accent tint.
struct PaneToolbarItems: ToolbarContent {
    @Environment(AppModel.self) private var model
    var pane: String
    var shortcuts = false
    /// Days: the page strip's toggle too.
    var strip = false

    var body: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Rectangle().fill(Primer.borderDefault).frame(width: 1, height: 16).padding(.horizontal, 4).accessibilityHidden(true)
        }
        .ownBackground()
        ToolbarItemGroup(placement: .primaryAction) {
            if shortcuts {
                if let id = model.selectedPageID, let page = model.page(id) {
                    ActionsMenu(label: "Manage Page \(model.pageNumber(page))") { PageActions(model: model, page: page) }
                }
                ShortcutsMenu().tint(Primer.fgMuted)
            }
            if strip {
                Button { model.stripShown.toggle() } label: { Image(systemName: "rectangle.bottomthird.inset.filled") }
                    .tint(Primer.fgMuted)
                    .help("\(model.stripShown ? "Hide" : "Show") Pages ⌥⌘P")
                    .accessibilityLabel("\(model.stripShown ? "Hide" : "Show") pages")
            }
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
        .task(id: ObjectIdentifier(session)) {
            // Full resolution, for the zooms; decoded off the main actor, once per session (openPage makes a new one
            // for the same page, e.g. after a signifier is saved).
            let url = session.imageURL
            session.photo = await Task.detached { url.flatMap { try? PageImaging.load($0) }.map { NSImage(cgImage: $0, size: .zero) } }.value
            session.photoLoaded = true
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
                if session.hasMarkSlot(line: index) { mark }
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

            ForEach(model.comments(page: session.page.id, line: index)) { note in
                if session.commentingLine == nil || session.editingComment?.id != note.id {
                    VStack(alignment: .leading, spacing: 3) {
                        NoteHeader(note: note) { model.editComment(note) }
                            .disabled(session.commentingLine != nil)
                        Text(note.text).font(Primer.body).foregroundStyle(Primer.fgDefault).textSelection(.enabled)
                    }
                    .padding(.vertical, 2).padding(.horizontal, 10)
                    .overlay(alignment: .leading) { Rectangle().fill(Primer.borderDefault).frame(width: 2) }
                    .frame(maxWidth: 560, alignment: .leading)
                    .padding(.leading, 52).padding(.top, 2).padding(.bottom, 8)
                    .accessibilityElement(children: .contain)
                }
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
        session.editingComment = nil
        session.commentDraft = ""
    }

    @ViewBuilder private var mark: some View {
        if let d = session.markDoubt(line: index), session.isOpen(d) {
            DoubtWord(session: session, doubt: d, isMark: true)
        } else {
            LineMark(session: session, line: index)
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
                    WordBoxPopover(session: session, doubt: nil)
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
                    WordBoxPopover(session: session, doubt: nil)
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
                .frame(minWidth: isMark ? 24 : 12, minHeight: isMark ? 24 : nil)
                .background(UnevenRoundedRectangle(topLeadingRadius: 3, topTrailingRadius: 3).fill(on ? Primer.attentionStrong : Primer.attentionSubtle))
                .overlay(alignment: .bottom) { Rectangle().fill(Primer.attentionFg).frame(height: 2) }
                .overlay { if on { RoundedRectangle(cornerRadius: 3).stroke(Primer.accentFg, lineWidth: 2).padding(-2) } }
                .contentShape(Rectangle())
                // On the word itself, so the arrow points at it: below a word, to the right of a
                // line-start mark (centred below a mark it would spill over the page list).
                .popover(isPresented: Binding(get: { session.selected == doubt.id },
                                              set: { if !$0, session.selected == doubt.id { session.selected = nil } }),
                         attachmentAnchor: .rect(.bounds), arrowEdge: isMark ? .trailing : .bottom) {
                    WordBoxPopover(session: session, doubt: doubt)
                }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(isMark ? "Check mark on line \(doubt.line + 1), \(model.profile.markName(doubt.main))"
                            : "Check \(doubt.main.isEmpty ? "missing words" : doubt.main)")
        .accessibilityHint(doubt.second.map { "Other reading: \(isMark ? model.profile.markName($0) : $0)" } ?? "Unclear")
    }

    private var display: String {
        if !doubt.main.isEmpty { return doubt.main }
        return doubt.kind == .insertLine ? "missing line" : "…"
    }
}

/// The word box, for a doubt or any clicked word (or a gap to insert one): the handwriting from the photo on top, then
/// why it is here with the other reading (⌥↩), the word to type, Accept (↩) and Can't Read (⌘.).
struct WordBoxPopover: View {
    @Environment(AppModel.self) private var model
    @Bindable var session: ReviewSession
    /// nil: a word nobody flagged, or an insertion (`session.word`).
    let doubt: ReviewDoubt?
    @FocusState private var focused: Bool

    var body: some View {
        let insert = doubt == nil && session.word?.insert == true
        let isMark = doubt?.kind == .mark
        let fieldLabel = isMark ? "Mark" : insert ? "New word" : "Word"
        VStack(spacing: 0) {
            HandwritingStrip(session: session, doubt: doubt)
            VStack(alignment: .leading, spacing: 10) {
                if let doubt { reasonRow(doubt) }
                if let doubt, isMark {
                    MarkPicker(session: session, line: doubt.line, marks: session.draft) { choice in
                        guard model.session === session, session.selected == doubt.id else { return }
                        session.draft = choice
                        model.acceptDraft()
                    }
                }
                TextField(fieldLabel, text: $session.draft)
                    .font(isMark ? Primer.signifier : Primer.transcript)
                    .padding(.vertical, 3)
                    .primerField(focused: true)
                    .focused($focused)
                    .onSubmit { model.acceptDraft() }
                    // ⇧⇥ arrives as the back-tab character, not as tab with shift.
                    .onKeyPress(keys: [.tab, KeyEquivalent("\u{19}")], phases: .down) { press in
                        guard doubt != nil else { return .ignored }
                        model.moveSelection(press.key == .tab && !press.modifiers.contains(.shift) ? 1 : -1)
                        return .handled
                    }
                    .onKeyPress(.return, phases: .down) { press in
                        // ⌥↩ would insert a line break; it takes the other reading, or does nothing.
                        guard press.modifiers.contains(.option) else { return .ignored }
                        if doubt != nil { model.acceptSecond() }
                        return .handled
                    }
                    .accessibilityLabel(fieldLabel)
                HStack(spacing: 8) {
                    Button { model.acceptDraft() } label: { KeyedTitle(title: doubt != nil ? "Accept" : insert ? "Insert" : "Fix", key: "↩", onEmphasis: true) }
                        .buttonStyle(PrimerButtonStyle(kind: .primary, height: 32))
                        .disabled(cannotClearMark)
                        .accessibilityHint("Return")
                    Button { model.markUnreadable() } label: { KeyedTitle(title: "Can't read", key: "⌘.") }
                        .buttonStyle(PrimerButtonStyle(height: 32))
                        .keyboardShortcut(".", modifiers: .command)
                        .accessibilityHint("Command period")
                }
                if let doubt, doubt.offersNewSignifier {
                    Button { model.newSignifierFromUnknown() } label: {
                        HStack {
                            Text("New Signifier…").foregroundStyle(Primer.fgDefault)
                            Spacer()
                            if doubt.second == nil { KeyCap(key: "⌥↩") }
                        }
                        .font(Primer.body)
                        .padding(.horizontal, 10)
                        .frame(height: 30)
                        .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.canvasSubtle))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                HStack {
                    if doubt != nil { Text("⇥ next · ⇧⇥ previous") }
                    Spacer()
                    Text(session.hasWordDraft ? "esc discard edit" : "esc close")
                }
                .font(.system(size: 11))
                .foregroundStyle(Primer.fgSubtle)
                .accessibilityHidden(true)
            }
            .padding(12)
        }
        .frame(width: isMark ? MarkPicker.width : 330)
        .background(Primer.canvasOverlay)
        .presentationBackground(Primer.canvasOverlay)
        .interactiveDismissDisabled(session.hasWordDraft)
        .onExitCommand {
            if doubt != nil { session.selected = nil } else { model.closeWord() }
        }
        .onAppear { focused = true }
    }

    private var cannotClearMark: Bool {
        guard let doubt, doubt.kind == .mark, LineMerge.typed(session.draft).isEmpty else { return false }
        return !session.canUseMark("", line: doubt.line, profile: model.profile)
    }

    /// Why the word is here, the other reading as a chip (click or ⌥↩), and the position among the page's doubts.
    private func reasonRow(_ doubt: ReviewDoubt) -> some View {
        let (n, total) = session.position(doubt)
        return HStack(spacing: 6) {
            Text(doubt.reason).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
            if let second = doubt.second {
                let other = doubt.kind == .mark ? model.profile.markName(second) : second.isEmpty ? "no word" : second
                Button { model.acceptSecond() } label: {
                    HStack(spacing: 5) {
                        Text(second.isEmpty ? "—" : second).font(Primer.smallStrong).foregroundStyle(Primer.fgDefault).lineLimit(1)
                        KeyCap(key: "⌥↩")
                    }
                    .padding(.leading, 8).padding(.trailing, 3)
                    .frame(height: 22)
                    .background(Capsule().fill(Primer.canvasSubtle))
                    .overlay(Capsule().strokeBorder(Primer.borderDefault))
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .disabled(doubt.kind == .mark && !session.canUseMark(second, line: doubt.line, profile: model.profile))
                .help("Use \(other)\(doubt.secondLabel.map { ", from \($0)" } ?? "") ⌥↩")
                .accessibilityLabel(doubt.kind != .mark && second.isEmpty ? "Remove the word" : "Use \(other)")
                .accessibilityHint("\(doubt.secondLabel.map { "From \($0). " } ?? "")Option Return")
            }
            Spacer(minLength: 4)
            Text("\(n) of \(total)").font(Primer.small).foregroundStyle(Primer.fgMuted).monospacedDigit()
                .accessibilityLabel("Item \(n) of \(total)")
            Button { model.moveSelection(-1) } label: { Image(systemName: "chevron.left").font(.system(size: 11, weight: .semibold)) }
                .buttonStyle(PrimerButtonStyle(kind: .invisible, height: 22)).help("Previous Word ⇧⇥")
                .accessibilityLabel("Previous word").accessibilityHint("Shift Tab")
            Button { model.moveSelection(1) } label: { Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)) }
                .buttonStyle(PrimerButtonStyle(kind: .invisible, height: 22)).help("Next Word ⇥")
                .accessibilityLabel("Next word").accessibilityHint("Tab")
        }
    }
}

/// A button title with its key cap, filling the button so two side by side are equal.
private struct KeyedTitle: View {
    let title: String
    let key: String
    var onEmphasis = false
    var body: some View {
        HStack(spacing: 8) {
            Text(title)
            KeyCap(key: key, onEmphasis: onEmphasis)
        }
        .frame(maxWidth: .infinity)
    }
}

/// A small bordered key label: ↩, ⌘., ⌥↩.
struct KeyCap: View {
    let key: String
    var onEmphasis = false
    var body: some View {
        Text(key)
            .font(.system(size: 11, weight: .medium))
            .foregroundStyle(onEmphasis ? Primer.fgOnEmphasis.opacity(0.9) : Primer.fgMuted)
            .padding(.horizontal, 4)
            .frame(minWidth: 18, minHeight: 16)
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(onEmphasis ? Primer.fgOnEmphasis.opacity(0.45) : Primer.borderDefault))
            .accessibilityHidden(true)
    }
}

/// The top of the word box: the word cropped from the photo at its grounded box, neighbours faded, outlined. While the
/// box is being found, the line's crop with "Finding on page…"; with neither, a plain "Not on the photo yet". Never a
/// guessed box. Only a spinner while the photo decodes; no strip without a photo or with word boxes Off.
struct HandwritingStrip: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession
    let doubt: ReviewDoubt?

    var body: some View {
        let noPhoto = session.imageURL == nil || (session.photoLoaded && session.photo == nil)
        if !noPhoto, model.services?.locator() != nil { strip }
    }

    private var strip: some View {
        // A missing line sits before `line`: show the line above the gap (the first line when it is at the top).
        let line = doubt.map { $0.kind == .insertLine ? max($0.line - 1, 0) : $0.line } ?? session.word?.line ?? 0
        let word = doubt.map { $0.main.isEmpty ? "missing words" : $0.main } ?? session.word?.text ?? ""
        let box = doubt.map(\.box) ?? session.wordRect
        let pending: Bool = if doubt != nil, case .pending? = model.boxStatus(session.page.id) { true } else { doubt == nil && session.findingWord }
        let crop = model.lineCrop(page: session.page.id, line: line)
        return ZStack {
            Primer.paper
            if !session.photoLoaded {
                ProgressView().controlSize(.small).accessibilityLabel("Loading photo")
            } else if let image = session.photo, let box {
                PhotoCrop(image: image, box: box, inset: CGSize(width: 160, height: 48), fade: true)
                    .accessibilityLabel("Handwriting for \(word)")
            } else if let image = session.photo, let crop {
                // The line, not a claim where the word is: no outline.
                PhotoCrop(image: image, box: crop, inset: CGSize(width: 8, height: 8), outline: false)
                    .accessibilityLabel(pending ? "Finding on page" : "Line \(line + 1) on the photo")
                if pending {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text("Finding on page…").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    }
                    .padding(.horizontal, 8)
                    .frame(height: 22)
                    .background(Capsule().fill(Primer.canvasOverlay.opacity(0.92)))
                    .overlay(Capsule().strokeBorder(Primer.borderDefault))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                    .padding(8)
                    .accessibilityHidden(true)
                }
            } else {
                HStack(spacing: 6) {
                    if pending { ProgressView().controlSize(.mini) }
                    Text("Not on the photo yet").font(Primer.small).foregroundStyle(Primer.fgMuted)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .frame(height: 96)
        .clipped()
        // Paper is light in both modes, like the photo, so faded ink and the labels on it use the light palette.
        .environment(\.colorScheme, .light)
        .overlay(alignment: .bottom) { Rectangle().fill(Primer.borderMuted).frame(height: 1) }
    }
}

/// The page photo fitted to the pane, with a box over each open doubt the model grounded. While a word is open, the
/// lines around it sit above the photo; the word itself, close up, is in its word box.
struct PhotoInspector: View {
    @Environment(AppModel.self) private var model
    let session: ReviewSession

    /// The selected word's grounded box (outlined), else its line's crop (not outlined: the line, not a claim
    /// where the word is).
    private var context: (box: NormalizedRect, outline: Bool, subject: String)? {
        if let d = session.selectedDoubt, let box = d.box { return (box, true, d.main) }
        guard let word = session.word else { return nil }
        if !session.findingWord, let box = session.wordRect { return (box, true, word.text) }
        return model.lineCrop(page: session.page.id, line: word.line).map { ($0, false, "line \(word.line + 1)") }
    }

    var body: some View {
        Group {
            if let image = session.photo {
                GeometryReader { geo in photo(image, in: geo.size) }
                    .padding(ReviewPhotoAspect.padding)
                    .preference(key: ReviewPhotoAspectKey.self,
                                value: ReviewPhotoAspect(ratio: image.size.width / max(image.size.height, 1)))
            } else if session.imageURL == nil {
                StateView(kind: .empty("photo", "No photo"))
            } else if session.photoLoaded {
                StateView(kind: .error("Couldn’t load the page photo.", retry: nil))
            } else {
                StateView(kind: .loading("Loading photo…"))
            }
        }
        .background(Primer.canvasDefault)
    }

    /// The whole page in view, shrunk to leave room for the context strip when a word is open.
    private func photo(_ image: NSImage, in size: CGSize) -> some View {
        let context = context
        let stripHeight = min(size.height * 0.22, 120)
        let ratio = image.size.width / max(image.size.height, 1)
        let width = min(size.width, max(0, size.height - (context == nil ? 0 : stripHeight + 12)) * ratio)
        return VStack(spacing: 12) {
            if let context {
                Zoom(image: image, box: context.box, outline: context.outline)
                    .frame(height: stripHeight)
                    .accessibilityLabel("Around \(context.subject)")
            }
            Image(nsImage: image)
                .resizable()
                .frame(width: width, height: width / ratio)
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay { boxes(in: CGSize(width: width, height: width / ratio)) }
                .accessibilityLabel("Photo of page \(model.pageNumber(session.page))")
                .overlay(alignment: .bottomLeading) {
                    // Bottom-left, and never over a box.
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
                        .accessibilityLabel(d.kind == .mark ? "Show mark \(model.profile.markName(d.main))" : "Show \(d.main)")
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

/// The lines around the selected word at reading size, the word outlined (or a line's crop, not outlined). The word
/// close up is the word box's handwriting strip; this is the context the strip leaves out.
struct Zoom: View {
    let image: NSImage
    let box: NormalizedRect
    var outline = true

    var body: some View {
        GeometryReader { geo in crop(in: geo.size) }
            .background(Primer.canvasSubtle)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Primer.borderDefault))
            // The magnified photo extends far past the clip; it must not take clicks meant for the photo's word boxes.
            .allowsHitTesting(false)
            .accessibilityElement(children: .ignore)
            .accessibilityAddTraits(.isImage)
    }

    /// About three lines tall and at most 60 % of the page wide, the box centred unless that runs off the page.
    private func crop(in size: CGSize) -> some View {
        let source = image.size
        let target = CGRect(x: box.x * source.width, y: box.y * source.height,
                            width: box.width * source.width, height: box.height * source.height)
            .intersection(CGRect(origin: .zero, size: source))
        return Color.clear.overlay(alignment: .topLeading) {
            if !target.isEmpty, size.width > 0, size.height > 0 {
                let close = min(max(1, size.width - 24) / max(target.width, 1), max(1, size.height - 20) / max(target.height, 1), 3)
                let scale = min(close * 0.55, size.width / (source.width * 0.60),
                                size.height / max(target.height * 3.4, source.height * 0.11))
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


/// `box` of the photo, centred and magnified (up to 3×) to leave `inset` around it; `fade` dims the ink either side.
struct PhotoCrop: View {
    let image: NSImage
    let box: NormalizedRect
    var inset: CGSize
    var outline = true
    var fade = false

    var body: some View {
        Color.clear
            .overlay {
                GeometryReader { geo in
                    let zw = geo.size.width, zh = geo.size.height
                    let w = image.size.width, h = image.size.height
                    let bw = box.width * w, bh = box.height * h
                    let k = min((zw - inset.width) / max(bw, 1), (zh - inset.height) / max(bh, 1), 3)
                    let cx = (box.x * w + bw / 2) * k, cy = (box.y * h + bh / 2) * k
                    // The word's half-width as a share of the strip, plus a little: fully inked; fading out to the edges.
                    let half = min(0.45, (bw * k / 2 + 10) / max(zw, 1))
                    ZStack(alignment: .topLeading) {
                        Image(nsImage: image).resizable().frame(width: w * k, height: h * k)
                            .offset(x: zw / 2 - cx, y: zh / 2 - cy)
                            .frame(width: zw, height: zh, alignment: .topLeading)
                            .mask {
                                if fade {
                                    LinearGradient(stops: [.init(color: .black.opacity(0.18), location: 0),
                                                           .init(color: .black, location: 0.5 - half),
                                                           .init(color: .black, location: 0.5 + half),
                                                           .init(color: .black.opacity(0.18), location: 1)],
                                                   startPoint: .leading, endPoint: .trailing)
                                } else {
                                    Color.black
                                }
                            }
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
