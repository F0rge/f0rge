import NibCore
import SwiftUI

/// Sidebar, list and detail. Sections without a list use two columns.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.undoManager) private var undoManager
    @SceneStorage("sidebarShown") private var sidebarStored = true
    @SceneStorage("listShown") private var listStored = true
    @SceneStorage("inspectorShown") private var inspectorStored = true

    var body: some View {
        @Bindable var model = model
        // macOS titles a three-column window from the content column (as Mail does), so the list column carries
        // the page or day title; Detail carries it too for when the list is hidden and for two-column sections.
        Group {
            if model.section.hasList {
                NavigationSplitView(columnVisibility: threeColumns) {
                    Sidebar().navigationSplitViewColumnWidth(min: 180, ideal: 220, max: 320)
                } content: {
                    ListColumn().windowTitle().navigationSplitViewColumnWidth(min: 200, ideal: 250, max: 380)
                } detail: {
                    Detail().windowTitle().detailToolbar()
                }
            } else {
                NavigationSplitView(columnVisibility: twoColumns) {
                    Sidebar().navigationSplitViewColumnWidth(min: 180, ideal: 220, max: 320)
                } detail: {
                    Detail().windowTitle().detailToolbar()
                }
            }
        }
        .animation(.easeInOut(duration: 0.2), value: model.inspectorShown)
        .onAppear {
            model.sidebarShown = sidebarStored
            model.listShown = listStored
            model.inspectorShown = inspectorStored
            model.undoManager = undoManager
        }
        .onChange(of: model.sidebarShown) { _, v in sidebarStored = v }
        .onChange(of: model.listShown) { _, v in listStored = v }
        .onChange(of: model.inspectorShown) { _, v in inspectorStored = v }
        .task {
            #if DEBUG
            Task { await DebugSnapshot.runIfRequested(model) }
            #endif
            await model.start()
        }
        .alert("Something went wrong", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            Button("OK") { model.error = nil }
        } message: {
            Text(model.error ?? "")
        }
        .sheet(isPresented: Binding(get: { model.splitPageID != nil }, set: { if !$0 { model.splitPageID = nil } })) {
            if let id = model.splitPageID { SplitSheet(pageID: id) }
        }
    }

    /// NavigationSplitView cannot show sidebar + detail without the list, so hiding the list hides both.
    private var threeColumns: Binding<NavigationSplitViewVisibility> {
        Binding(get: {
            !model.listShown ? .detailOnly : model.sidebarShown ? .all : .doubleColumn
        }, set: { v in
            switch v {
            case .all: model.sidebarShown = true; model.listShown = true
            case .doubleColumn: model.sidebarShown = false; model.listShown = true
            case .detailOnly: model.sidebarShown = false; model.listShown = false
            default: break
            }
        })
    }

    private var twoColumns: Binding<NavigationSplitViewVisibility> {
        Binding(get: { model.sidebarShown ? .all : .detailOnly },
                set: { model.sidebarShown = $0 != .detailOnly })
    }
}

struct Sidebar: View {
    @Environment(AppModel.self) private var model
    @FocusState private var focused: Bool
    /// VoiceOver follows the selected item, as in `SelectList`: the focusable container has no press action.
    @AccessibilityFocusState private var voiceOver: Section?
    @State private var naming = false
    @State private var newName = ""

    private var order: [Section] {
        [.review, .days, .tasks, .glossary, .importer] + model.notebooks.map { .notebook($0) } + [.settings]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Label { Text("Nib") } icon: { NibMark().frame(width: 16, height: 16).accessibilityHidden(true) }
                .font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
                .padding(.horizontal, 8).padding(.bottom, 12)
            item(.review, icon: "tray", count: model.load.isReady ? model.reviewPages.count : nil)
            item(.days, icon: "calendar")
            item(.tasks, icon: "checklist", count: model.load.isReady ? model.openTaskCount : nil)
            item(.glossary, icon: "text.alignleft", count: model.load.isReady && !model.suggestions.isEmpty ? model.suggestions.count : nil)
            item(.importer, icon: "square.and.arrow.down")
            HStack {
                Text("Notebooks").font(Primer.smallStrong).foregroundStyle(Primer.fgMuted)
                Spacer()
                Button { newName = ""; naming = true } label: { Image(systemName: "plus").font(.system(size: 11, weight: .semibold)) }
                    .buttonStyle(.primerInvisible).help("New Notebook").accessibilityLabel("New notebook")
            }
            .padding(.horizontal, 8).padding(.top, 16).padding(.bottom, 4)
            ForEach(model.notebooks) { notebook in
                item(.notebook(notebook), icon: nil)
            }
            Spacer(minLength: 12)
            item(.settings, icon: "gearshape")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Primer.canvasSubtle)
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onMoveCommand { direction in
            let i = order.firstIndex(of: model.section) ?? 0
            switch direction {
            case .up: model.section = order[max(i - 1, 0)]
            case .down: model.section = order[min(i + 1, order.count - 1)]
            default: break
            }
            voiceOver = model.section
        }
        .onChange(of: focused) { _, now in if now { voiceOver = model.section } }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Main")
        .notebookNamer(isPresented: $naming, name: $newName)
    }

    private func item(_ section: Section, icon: String?, count: Int? = nil) -> some View {
        let on = model.section == section
        return Button { model.section = section; focused = true } label: {
            HStack(spacing: 8) {
                if let icon {
                    Image(systemName: icon).frame(width: 16).foregroundStyle(Primer.fgMuted)
                } else {
                    Color.clear.frame(width: 16, height: 1)
                }
                Text(section.title).font(on ? Primer.bodyStrong : Primer.body).foregroundStyle(Primer.fgDefault)
                Spacer(minLength: 4)
                if let count { Counter(value: count) }
            }
            .padding(.horizontal, 8)
            .frame(height: 30)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(on ? Primer.neutralMuted : .clear))
            .overlay { if on && focused { FocusRing() } }
            .contentShape(Rectangle())

        }
        .buttonStyle(.plain)
        .accessibilityFocused($voiceOver, equals: section)
        .accessibilityAddTraits(on ? [.isSelected] : [])
        .accessibilityValue(count.map { "\($0)" } ?? "")
    }
}

/// The app icon's nib (`Resources/AppIcon.icon/Assets/nib.svg`): a Reuleaux triangle with rounded corners,
/// split by a slit with a breather hole. Geometry in the icon's 200-unit design grid.
struct NibMark: Shape {
    func path(in rect: CGRect) -> Path {
        // Each side is an 84-radius arc centred on the opposite corner.
        var reuleaux = Path()
        reuleaux.move(to: CGPoint(x: 58, y: 70))
        for (cx, cy, from) in [(100.0, 142.7, -120.0), (58.0, 70.0, 0.0), (142.0, 70.0, 120.0)] {
            reuleaux.addArc(center: CGPoint(x: cx, y: cy), radius: 84, startAngle: .degrees(from), endAngle: .degrees(from + 60), clockwise: false)
        }
        reuleaux.closeSubpath()
        // The SVG strokes the outline 6 wide with round joins, which rounds the three corners.
        let nib = reuleaux.union(reuleaux.strokedPath(StrokeStyle(lineWidth: 6, lineJoin: .round)))
            .subtracting(Path(CGRect(x: 97, y: 50, width: 6, height: 100)))
            .subtracting(Path(ellipseIn: CGRect(x: 91, y: 85, width: 18, height: 18)))
        // Fit the outline's box (x 55...145, y ~55.7...145.7) to the rect, centred.
        let box = nib.boundingRect, scale = min(rect.width / box.width, rect.height / box.height)
        return nib.applying(CGAffineTransform(translationX: rect.midX, y: rect.midY)
            .scaledBy(x: scale, y: scale).translatedBy(x: -box.midX, y: -box.midY))
    }
}

extension View {
    /// The New Notebook prompt; new pages go into the notebook it creates.
    func notebookNamer(isPresented: Binding<Bool>, name: Binding<String>) -> some View {
        modifier(NotebookNamer(isPresented: isPresented, name: name))
    }
}

private struct NotebookNamer: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var isPresented: Bool
    @Binding var name: String

    func body(content: Content) -> some View {
        content.alert("New Notebook", isPresented: $isPresented) {
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Create") { model.createNotebook(name) }
        }
    }
}

struct ListColumn: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        switch model.load {
        case .loading: StateView(kind: .loading("Loading…")).background(Primer.canvasDefault)
        case .failed: Primer.canvasDefault
        case .ready:
            switch model.section {
            case .review: ReviewList()
            case .days, .notebook: DayList()
            case .glossary: GlossaryList()
            default: EmptyView()
            }
        }
    }
}

struct Detail: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        switch model.load {
        case .loading:
            StateView(kind: .loading("Opening your journal…")).background(Primer.canvasDefault)
        case let .failed(message):
            StateView(kind: .error(message, retry: { Task { await model.reload() } })).background(Primer.canvasDefault)
        case .ready:
            switch model.section {
            case .review: ReviewDetail()
            case .days, .notebook: DayDetail()
            case .tasks: TasksView()
            case .glossary: GlossaryDetail()
            case .importer: ImportView()
            case .settings: SettingsView()
            }
        }
    }
}

extension AppModel {
    /// The toolbar title and subtitle: the open page or day, else the section.
    var windowTitle: (title: String, subtitle: String) {
        guard load.isReady else { return (section.title, "") }
        switch section {
        case .review:
            guard let s = session else { return (section.title, "") }
            return ("Page \(s.page.order)", [notebookName(s.page), s.dateRange].compactMap { $0 }.joined(separator: " · "))
        case .days, .notebook:
            guard let doc = days.first(where: { $0.id == selectedDayID }) else { return (section.title, "") }
            return (DayFormat.title(doc, long: true), pagesLabel(doc))
        default:
            return (section.title, "")
        }
    }
}

extension View {
    func windowTitle() -> some View { modifier(WindowTitle()) }

    /// No toolbar backdrop over the detail: it drew an empty grey band above the page. The list column has none either.
    func detailToolbar() -> some View { toolbarBackground(.hidden, for: .windowToolbar) }
}

private struct WindowTitle: ViewModifier {
    @Environment(AppModel.self) private var model
    func body(content: Content) -> some View {
        let t = model.windowTitle
        content.navigationTitle(t.title).navigationSubtitle(t.subtitle)
    }
}

extension AppModel.Load {
    var isReady: Bool { if case .ready = self { true } else { false } }
}
