import NibCore
import SwiftUI

/// The sidebar, page menus and menu bar all present their prompts from the main window.
@MainActor @Observable final class LibraryPrompts {
    var naming = false
    var name = ""
    var renaming: Notebook?
    var importTarget = false
    var deletion: Deletion?

    func nameNotebook(_ notebook: Notebook? = nil, importTarget: Bool = false) {
        renaming = notebook
        name = notebook?.name ?? ""
        self.importTarget = importTarget
        naming = true
    }

    /// Keep the exact set shown in the confirmation. An import that finishes while the dialog is
    /// open must never silently add another page to the deletion.
    struct Deletion {
        let notebook: Notebook?
        let ids: Set<PageID>
        let title: String
        let message: String
    }
}

extension AppModel {
    var activeLibraryPage: PageRecord? {
        if showsDays { return journalPages.first { $0.id == journalPageID } }
        return section == .review ? selectedPageID.flatMap(page) : nil
    }

    func confirmDeletion(of notebook: Notebook) {
        let ids = Set(pages.lazy.filter { $0.notebookID == notebook.id }.map(\.id))
        confirmDeletion(notebook: notebook, ids: ids, title: "Delete notebook “\(notebook.name)”?")
    }

    func confirmDeletion(of page: PageRecord) {
        let name = notebookName(page).map { " from “\($0)”" } ?? ""
        confirmDeletion(notebook: nil, ids: [page.id], title: "Delete Page \(pageNumber(page))\(name)?")
    }

    private func confirmDeletion(notebook: Notebook?, ids: Set<PageID>, title: String) {
        if let session, session.commentingLine != nil, ids.contains(session.page.id) {
            error = "Save or cancel your open note in Review before deleting its page."
            return
        }
        finishJournalNote()
        do {
            let files = try LibraryRemoval.unusedImages(notebookID: notebook?.id, expectedPages: ids, notebooks: notebooks, pages: pages)
            let notes = comments.count { note in
                if case let .line(page, _) = note.anchor { return ids.contains(page) }
                return false
            }
            func count(_ n: Int, _ noun: String) -> String { "\(n) \(noun)\(n == 1 ? "" : "s")" }
            var message = ids.isEmpty ? "This notebook is empty." :
                "This permanently deletes \(count(ids.count, "page")), \(count(notes, "line note")) and \(count(files.count, "image file")) from Nib, including the readings and corrections. Day notes and photos used by other pages stay."
            if let notebook {
                let retained = comments.count { note in
                    if case let .day(_, id) = note.anchor { return id == notebook.id }
                    return false
                }
                if retained > 0 {
                    message += " Nib will keep \(count(retained, "day note")) from this notebook in the library, hidden from other notebooks."
                }
            }
            if notebook != nil, notebooks.count == 1 { message += " Nib will create an empty Notebook 1." }
            libraryPrompts.deletion = .init(notebook: notebook, ids: ids, title: title, message: message + " This can’t be undone.")
        } catch { self.error = Self.message(error) }
    }
}

struct LibraryDialogs: ViewModifier {
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        @Bindable var prompts = model.libraryPrompts
        content
            .sheet(isPresented: $prompts.naming) {
                NotebookNameSheet(model: model, prompts: prompts)
            }
            .confirmationDialog(prompts.deletion?.title ?? "", isPresented: Binding(
                get: { prompts.deletion != nil }, set: { if !$0 { prompts.deletion = nil } }
            ), titleVisibility: .visible, presenting: prompts.deletion) { request in
                Button(request.notebook == nil ? "Delete Page" : "Delete Notebook", role: .destructive) {
                    if let notebook = request.notebook { model.deleteNotebook(notebook, expectedPages: request.ids) }
                    else if let id = request.ids.first { model.removePage(id) }
                }
                Button("Cancel", role: .cancel) {}
            } message: { request in Text(request.message) }
    }
}

private struct NotebookNameSheet: View {
    let model: AppModel
    @Bindable var prompts: LibraryPrompts
    @FocusState private var focused: Bool

    var body: some View {
        let notebook = prompts.renaming
        VStack(alignment: .leading, spacing: 16) {
            Text(notebook == nil ? "New Notebook" : "Rename Notebook").font(Primer.title)
            TextField("Name", text: $prompts.name)
                .primerField(focused: focused).focused($focused)
                .accessibilityLabel("Notebook name")
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { prompts.naming = false }
                    .buttonStyle(.primer).keyboardShortcut(.cancelAction)
                Button(notebook == nil ? "Create" : "Rename") {
                    prompts.naming = false
                    if let notebook { model.renameNotebook(notebook, to: prompts.name) }
                    else { model.createNotebook(prompts.name, target: prompts.importTarget) }
                }
                .buttonStyle(.primerPrimary).keyboardShortcut(.defaultAction)
                .disabled(prompts.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(20).frame(width: 350).background(Primer.canvasDefault)
        .onAppear { focused = true }
    }
}

struct NotebookActions: View {
    let model: AppModel
    let notebook: Notebook

    var body: some View {
        Button("Rename Notebook…") { model.libraryPrompts.nameNotebook(notebook) }
        Button("Use for Imports") { model.setNotebook(notebook.id) }
            .disabled(model.currentNotebookID == notebook.id)
        Divider()
        Button("Delete Notebook…", role: .destructive) { model.confirmDeletion(of: notebook) }
    }
}

struct PageActions: View {
    let model: AppModel
    let page: PageRecord
    /// All Pages dismisses its sheet before presenting a confirmation or a possible error.
    var perform: (@escaping () -> Void) -> Void = { $0() }

    var body: some View {
        Menu("Move Page to Notebook") {
            ForEach(model.notebooks) { notebook in
                Button(notebook.name) { perform { model.movePage(page, to: notebook) } }
                    .disabled(notebook.id == page.notebookID)
            }
        }
        .disabled(model.notebooks.count < 2)
        Button("Delete Page…", role: .destructive) { perform { model.confirmDeletion(of: page) } }
    }
}

/// A visible companion to the context menu on a notebook or selected page.
struct ActionsMenu<Actions: View>: View {
    var label: String
    @ViewBuilder var actions: () -> Actions

    var body: some View {
        Menu { actions() } label: { Image(systemName: "ellipsis") }
            .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.primerInvisible).fixedSize()
            .help(label).accessibilityLabel(label).id(label)
    }
}
