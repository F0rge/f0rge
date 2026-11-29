import JournalCore
import SwiftUI

@main
struct JournalApp: App {
    @State private var model = AppModel { try await AppServices.make() }

    var body: some Scene {
        Window("Journal", id: "main") {
            RootView()
                .environment(model)
                .frame(minWidth: 760, minHeight: 480)
                .tint(Primer.accentFg)
        }
        .windowToolbarStyle(.unified)
        .commands {
            ImportFromDevicesCommands()
            CommandGroup(replacing: .newItem) {
                Button("Import Photos…") {
                    model.section = .importer
                    model.showImporter = true
                }
                .keyboardShortcut("o")
            }
            CommandGroup(after: .sidebar) {
                PaneMenuItems(model: model)
            }
            CommandMenu("Review") {
                ReviewMenuItems(model: model, includeAll: false)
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

/// View menu: sidebar, list and photo toggles. SidebarCommands is not used: it could not see the split view's
/// state and stayed a disabled "Show Sidebar". NavigationSplitView cannot show the sidebar without the list,
/// so showing the sidebar shows the list, and hiding the list hides both.
struct PaneMenuItems: View {
    let model: AppModel
    var body: some View {
        let sidebar = model.sidebarShown && (model.listShown || !model.section.hasList)
        Button(sidebar ? "Hide Sidebar" : "Show Sidebar") {
            if sidebar { model.sidebarShown = false } else { model.sidebarShown = true; model.listShown = true }
        }
        .keyboardShortcut("s", modifiers: [.control, .command])
        Button(!model.listShown ? "Show List" : sidebar ? "Hide Sidebar and List" : "Hide List") { model.listShown.toggle() }
            .keyboardShortcut("l", modifiers: [.control, .command])
            .disabled(!model.section.hasList)
        Button(model.inspectorShown ? "Hide Photo" : "Show Photo") { model.inspectorShown.toggle() }
            .keyboardShortcut("i", modifiers: [.option, .command])
    }
}

/// Every Review command with its shortcut, for the Review menu and the toolbar's shortcuts menu.
struct ReviewMenuItems: View {
    let model: AppModel
    var includeAll: Bool

    var body: some View {
        let session = model.section == .review ? model.session : nil
        let reviewing = session != nil
        let boxOpen = session?.selected != nil
        // ⇥ opens the first open word when no box is open, unless a line or comment is being typed.
        let canStepWords = session.map { $0.focusedLine == nil && $0.commentingLine == nil && !$0.open.isEmpty } ?? false
        Button("Accept") { model.acceptDraft() }.keyboardShortcut(.return, modifiers: []).disabled(!boxOpen)
        Button("Use Other Reading") { model.acceptSecond() }.keyboardShortcut(.return, modifiers: .option)
            .disabled(!boxOpen || (session?.selectedDoubt.map { $0.second == nil && !$0.offersNewSignifier } ?? true))
        Button("Next Word") { model.moveSelection(1) }.keyboardShortcut(.tab, modifiers: []).disabled(!canStepWords)
        Button("Previous Word") { model.moveSelection(-1) }.keyboardShortcut(.tab, modifiers: .shift).disabled(!canStepWords)
        Button("Accept All") { model.acceptAll() }.keyboardShortcut(.return, modifiers: [.shift, .command])
            .disabled(session?.open.isEmpty != false)
        Divider()
        Button("Done & Next Page") { model.done() }.keyboardShortcut(.return, modifiers: .command).disabled(!reviewing)
        Button("Next Page") { model.stepPage(1) }.keyboardShortcut("]", modifiers: .command).disabled(!model.canStep(1))
        Button("Previous Page") { model.stepPage(-1) }.keyboardShortcut("[", modifiers: .command).disabled(!model.canStep(-1))
        Divider()
        if includeAll {
            PaneMenuItems(model: model)
            Divider()
        }
        Button("Add Comment") { model.startComment() }.keyboardShortcut("k", modifiers: [.shift, .command]).disabled(!reviewing)
        Button("Adjust Split…") { model.splitPageID = session?.page.id }
            .disabled(!(session.map { model.canAdjustSplit($0.page.id) } ?? false))

        if includeAll {
            Button("Undo") { model.undoManager?.undo() }.keyboardShortcut("z").disabled(model.undoManager?.canUndo != true)
            Button("Close") {}.keyboardShortcut(.escape, modifiers: []).disabled(true)
        }
    }
}
