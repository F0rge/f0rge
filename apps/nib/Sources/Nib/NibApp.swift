import NibCore
import SwiftUI

@main
struct NibApp: App {
    @State private var model = AppModel { try await AppServices.make() }

    init() {
        // An Objective-C exception that AppKit swallows inside a main-actor Task leaves Swift's executor tracking on a
        // dead frame: the main queue stops draining (reading and saves stop silently) and the next MainActor check
        // crashes far from the cause. Crash at the exception instead, with its backtrace.
        UserDefaults.standard.register(defaults: ["NSApplicationCrashOnExceptions": true])
    }

    var body: some Scene {
        Window("Nib", id: "main") {
            RootView()
                .environment(model)
                .frame(minWidth: 641, minHeight: 480) // detail 320 + divider + photo 320 (`PaneFit`)
                .tint(Primer.accentFg)
        }
        .windowToolbarStyle(.unified)
        .commands {
            ImportFromDevicesCommands()
            CommandGroup(replacing: .newItem) {
                Button("Add Pages…") { model.addPages(choosing: true) }
                    .keyboardShortcut("o").disabled(model.managingLibrary)
                Button("New Notebook…") { model.libraryPrompts.nameNotebook() }
                    .keyboardShortcut("n").disabled(!model.load.isReady || model.managingLibrary)
            }
            CommandGroup(after: .sidebar) {
                PaneMenuItems(model: model)
                Divider()
                ForEach(Array(Section.journal.enumerated()), id: \.offset) { i, section in
                    Button(section.title) { model.section = section }
                        .keyboardShortcut(KeyEquivalent(Character("\(i + 1)")))
                }
            }
            CommandMenu("Library") {
                Group {
                    Menu("Open Notebook") {
                        ForEach(model.notebooks) { notebook in
                            Button(notebook.name) { model.section = .notebook(notebook) }
                        }
                    }
                    if let notebook = model.section.notebook {
                        NotebookActions(model: model, notebook: notebook)
                    }
                    if let page = model.activeLibraryPage {
                        Divider()
                        PageActions(model: model, page: page)
                    }
                }
                .disabled(!model.load.isReady || model.managingLibrary)
            }
            CommandMenu("Review") {
                ReviewMenuItems(model: model, includeAll: false).disabled(model.managingLibrary)
            }
        }

        Settings {
            SettingsView(inSettingsWindow: true)
                .environment(model)
                .frame(width: 520)
                .tint(Primer.accentFg)
                .task { await model.start() }
        }
    }
}

/// View menu: sidebar, list, photo and page strip toggles, and Days' reading mode. SidebarCommands is not used: Nib
/// draws its own panes.
struct PaneMenuItems: View {
    let model: AppModel
    var body: some View {
        Button(model.sidebarShown ? "Hide Sidebar" : "Show Sidebar") { model.sidebarShown.toggle() }
            .keyboardShortcut("s", modifiers: [.control, .command])
        Button(model.listShown ? "Hide List" : "Show List") { model.listShown.toggle() }
            .keyboardShortcut("l", modifiers: [.control, .command])
            .disabled(!model.section.hasList)
        Button(model.inspectorShown ? "Hide Photo" : "Show Photo") { model.inspectorShown.toggle() }
            .keyboardShortcut("i", modifiers: [.option, .command])
            .disabled(!model.section.hasPhotoPane)
        Button(model.stripShown ? "Hide Pages" : "Show Pages") { model.stripShown.toggle() }
            .keyboardShortcut("p", modifiers: [.option, .command])
            .disabled(!model.showsDays)
        Button(model.showsFreeflow ? "Read by Day" : "Read as Freeflow") {
            model.setJournalMode(model.journalMode == .days ? .freeflow : .days)
        }
        .disabled(!model.showsDays)
    }
}

/// Every Review command with its shortcut, for the Review menu and the toolbar's shortcuts menu.
struct ReviewMenuItems: View {
    let model: AppModel
    var includeAll: Bool

    var body: some View {
        let session = model.section == .review ? model.session : nil
        let reviewing = session != nil
        let boxOpen = session.map { $0.selected != nil || $0.word != nil } ?? false
        // ⇥ opens the first open word when no box is open, unless a line or comment is being typed.
        let canStepWords = session.map { $0.focusedLine == nil && $0.commentingLine == nil && !$0.open.isEmpty } ?? false
        Button("Accept") { model.acceptDraft() }.keyboardShortcut(.return, modifiers: []).disabled(!boxOpen)
        Button("Use Other Reading") { model.acceptSecond() }.keyboardShortcut(.return, modifiers: .option)
            .disabled(!boxOpen || (session?.selectedDoubt.map { $0.second == nil && !$0.offersNewSignifier } ?? true))
        Button("Can't Read") { model.markUnreadable() }.keyboardShortcut(".", modifiers: .command).disabled(!boxOpen)
        Button("Next Word") { model.moveSelection(1) }.keyboardShortcut(.tab, modifiers: []).disabled(!canStepWords)
        Button("Previous Word") { model.moveSelection(-1) }.keyboardShortcut(.tab, modifiers: .shift).disabled(!canStepWords)
        if let session {
            // Tab steps through flags. The menu also reaches marks the readers agreed on.
            Menu("Change Mark") {
                ForEach(session.parsed.lines.indices, id: \.self) { line in
                    if session.hasMarkSlot(line: line) {
                        Button("Line \(line + 1) · \(model.profile.markName(session.marksText(line)))") {
                            if let d = session.markDoubt(line: line), session.isOpen(d) {
                                if session.selected != d.id { model.pick(d) }
                            } else {
                                session.openMark(line: line)
                            }
                        }
                    }
                }
            }
            .disabled(session.editingLine != nil || session.commentingLine != nil)
        }
        Button("Accept All") { model.acceptAll() }.keyboardShortcut(.return, modifiers: [.shift, .command])
            .disabled(session?.open.isEmpty != false)
        Divider()
        Button(model.journalNoteDraft != nil || session?.commentingLine != nil ? "Save Note" : "Done & Next Page") {
            if model.showsDays { model.saveJournalNote() } else { model.done() }
        }
        .keyboardShortcut(.return, modifiers: .command).disabled(model.showsDays ? model.journalNoteDraft == nil : session?.canFinishOrSaveNote != true)
        let unit = model.showsDays ? "Day" : "Page"
        Button("Next " + unit) { model.go(1) }.keyboardShortcut("]", modifiers: .command).disabled(!model.canGo(1))
        Button("Previous " + unit) { model.go(-1) }.keyboardShortcut("[", modifiers: .command).disabled(!model.canGo(-1))
        Divider()
        if includeAll {
            PaneMenuItems(model: model)
            Divider()
        }
        Button("Add Note") {
            if model.showsDays { model.startJournalNote() } else { model.startComment() }
        }
        .keyboardShortcut("k", modifiers: [.shift, .command])
        .disabled(!reviewing && model.journalNoteAnchor == nil)
        Button("Adjust Split…") { model.splitPageID = session?.page.id }
            .disabled(!(session.map { model.canAdjustSplit($0.page.id) } ?? false))
        Button("Show Reasoning…") { model.reasoningPageID = session?.page.id }
            .disabled(!(session.map { model.readTraces[$0.page.id] != nil } ?? false))

        if includeAll {
            Button("Undo") { model.undoManager?.undo() }.keyboardShortcut("z").disabled(model.undoManager?.canUndo != true)
            Button("Close") {}.keyboardShortcut(.escape, modifiers: []).disabled(true)
        }
    }
}
