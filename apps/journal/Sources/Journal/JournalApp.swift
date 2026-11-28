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
            SidebarCommands()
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
            SettingsView()
                .environment(model)
                .frame(width: 520)
                .tint(Primer.accentFg)
                .task { await model.start() }
        }
    }
}

/// View menu: list and photo toggles (the sidebar toggle comes from SidebarCommands, ⌃⌘S).
struct PaneMenuItems: View {
    let model: AppModel
    var body: some View {
        Button(model.listShown ? "Hide List" : "Show List") { model.listShown.toggle() }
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
        let reviewing = model.section == .review && model.session != nil
        let boxOpen = reviewing && model.session?.selected != nil
        Button("Accept") { model.acceptDraft() }.keyboardShortcut(.return, modifiers: []).disabled(!boxOpen)
        Button("Use Other Reading") { model.acceptSecond() }.keyboardShortcut(.return, modifiers: .option)
            .disabled(!boxOpen || model.session?.selectedDoubt?.second == nil)
        Button("Next Word") { model.moveSelection(1) }.keyboardShortcut(.tab, modifiers: []).disabled(!boxOpen)
        Button("Previous Word") { model.moveSelection(-1) }.keyboardShortcut(.tab, modifiers: .shift).disabled(!boxOpen)
        Button("Accept All") { model.acceptAll() }.keyboardShortcut(.return, modifiers: [.shift, .command])
            .disabled(!reviewing || model.session?.open.isEmpty != false)
        Divider()
        Button("Done & Next Page") { model.done() }.keyboardShortcut(.return, modifiers: .command).disabled(!reviewing)
        Button("Next Page") { model.stepPage(1) }.keyboardShortcut("]", modifiers: .command).disabled(!model.canStep(1))
        Button("Previous Page") { model.stepPage(-1) }.keyboardShortcut("[", modifiers: .command).disabled(!model.canStep(-1))
        Divider()
        if includeAll {
            Button(model.sidebarShown ? "Hide Sidebar" : "Show Sidebar") { model.sidebarShown.toggle() }
                .keyboardShortcut("s", modifiers: [.control, .command])
            PaneMenuItems(model: model)
            Divider()
        }
        Button("Add Comment") { model.startComment() }.keyboardShortcut("k", modifiers: [.shift, .command]).disabled(!reviewing)
        if includeAll {
            Button("Undo") { model.undoManager?.undo() }.keyboardShortcut("z").disabled(model.undoManager?.canUndo != true)
            Button("Close") {}.keyboardShortcut(.escape, modifiers: []).disabled(true)
        }
    }
}
