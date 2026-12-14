import NibCore
import SwiftUI

/// Sidebar | list | detail | photo, in Nib's own panes (`Panes.swift`). Sections without a list skip it; the photo
/// pane (Review's photo, Days' page photos) is the trailing pane; Days adds the page strip along the bottom.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.undoManager) private var undoManager
    @SceneStorage("sidebarShown") private var sidebarStored = true
    @SceneStorage("listShown") private var listStored = true
    @SceneStorage("inspectorShown") private var inspectorStored = true
    @AppStorage("pane.sidebar") private var sidebarWidth = Double(Pane.sidebarIdeal)
    @AppStorage("pane.list") private var listWidth = Double(Pane.listIdeal)
    /// The photo pane's share of the detail plus photo area.
    @AppStorage("pane.photo") private var photoShare = Pane.photoIdeal
    @AppStorage("pane.strip") private var stripHeight = Double(Pane.stripIdeal)
    @SceneStorage("stripShown") private var stripStored = true
    /// The pane being dragged and its proposed width; stored when the drag ends.
    @State private var drag: (pane: Pane, width: CGFloat)?
    @State private var reviewPhotoAspect: ReviewPhotoAspect?

    var body: some View {
        GeometryReader { geo in panes(geo.size) }
            // Runs up under the toolbar, so the band above every pane is one colour.
            .background(Primer.canvasDefault)
            .windowTitle()
            .detailToolbar()
            .toolbar {
                // Always there, as the split view's was: the way back after dragging the sidebar shut, and it keeps
                // the toolbar's height when a section has no items of its own.
                ToolbarItem(placement: .navigation) {
                    Button { model.sidebarShown.toggle() } label: { Image(systemName: "sidebar.leading") }
                        .help("\(model.sidebarShown ? "Hide" : "Show") Sidebar ⌃⌘S")
                        .accessibilityLabel(model.sidebarShown ? "Hide sidebar" : "Show sidebar")
                }
                .ownBackground() // a plain icon on macOS 26, so the page arrows keep their own capsule
            }
            .animation(.easeInOut(duration: 0.2), value: [model.sidebarShown, model.listShown, model.inspectorShown, model.stripShown])
            .onAppear {
                model.sidebarShown = sidebarStored
                model.listShown = listStored
                model.inspectorShown = inspectorStored
                model.stripShown = stripStored
            }
            // The window can supply its undo manager after the first appearance.
            .onChange(of: undoManager, initial: true) { _, manager in model.undoManager = manager }
            .onChange(of: model.sidebarShown) { _, v in sidebarStored = v }
            .onChange(of: model.listShown) { _, v in listStored = v }
            .onChange(of: model.inspectorShown) { _, v in inspectorStored = v }
            .onChange(of: model.stripShown) { _, v in stripStored = v }
            // Kept while the next page's photo loads (no preference then), so the pane does not widen and snap back.
            .onPreferenceChange(ReviewPhotoAspectKey.self) { if let aspect = $0 { reviewPhotoAspect = aspect } }
            .onChange(of: model.section) { _, _ in model.restoreJournalSelection() }
            .onChange(of: model.selectedDayID) { _, _ in
                // Freeflow moves the selection as you scroll, so a note being written there stays open.
                if !model.showsFreeflow { model.finishJournalNote() }
                model.restoreJournalSelection()
            }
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
            .sheet(isPresented: Binding(get: { model.reasoningPageID != nil }, set: { if !$0 { model.reasoningPageID = nil } })) {
                if let id = model.reasoningPageID { ReasoningSheet(pageID: id) }
            }
            // Here rather than on Import, so ⌘O and File › Import from iPhone work from every section.
            .fileImporter(isPresented: Binding(get: { model.showImporter }, set: { model.showImporter = $0 }),
                          allowedContentTypes: [.folder, .image], allowsMultipleSelection: true) { result in
                if case let .success(urls) = result {
                    model.importFiles(urls)
                    model.section = .importer
                }
            }
            .importsItemProviders([.image]) { providers in
                model.importProviders(providers)
                return true
            }
    }

    private func panes(_ size: CGSize) -> some View {
        let wantSidebar = model.sidebarShown ? width(.sidebar, stored: CGFloat(sidebarWidth), in: Pane.sidebarRange) : nil
        let wantList = model.listShown && model.section.hasList ? width(.list, stored: CGFloat(listWidth), in: Pane.listRange) : nil
        // The detail keeps 320 and the photo 320: the sidebar and list shrink or collapse first (`PaneFit`).
        let fit = PaneFit.fit(window: Double(size.width),
                              sidebar: wantSidebar.map { .init(width: Double($0), min: Double(Pane.sidebarRange.lowerBound)) },
                              list: wantList.map { .init(width: Double($0), min: Double(Pane.listRange.lowerBound)) },
                              photo: model.inspectorShown && model.section.hasPhotoPane)
        let sidebar = fit.sidebar.map { CGFloat($0) }, list = fit.list.map { CGFloat($0) }
        let area = max(CGFloat(fit.area), 0)
        // Review's photo pane stops at the width of the page fitted to its height: the last photo shown until the
        // next one is decoded.
        let reviewWidth = model.section == .review ? reviewPhotoAspect?.maximumPaneWidth(height: size.height) : nil
        let photoRange = Pane.photoRange(in: area, maximumWidth: reviewWidth)
        let photo = fit.photo ? width(.photo, stored: CGFloat(photoShare) * area, in: photoRange) : nil
        // The strip gives way first when the window gets short, like the sidebar when it gets narrow.
        let stripRange = Pane.stripRange.lowerBound...max(Pane.stripRange.lowerBound, min(Pane.stripRange.upperBound, size.height - Pane.aboveStripMin))
        let strip = model.stripShown && model.showsDays && model.load.isReady && !model.stripPages.isEmpty
            && size.height - Pane.stripRange.lowerBound >= Pane.aboveStripMin
            ? width(.strip, stored: CGFloat(stripHeight), in: stripRange) : nil
        return HStack(spacing: 0) {
            if let sidebar {
                Sidebar().frame(width: sidebar).clipped()
                divider(.sidebar, "Resize sidebar", width: sidebar, range: Pane.sidebarRange, ideal: Pane.sidebarIdeal, area: area)
            }
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    if let list {
                        ListColumn().frame(width: list).clipped()
                        divider(.list, "Resize list", width: list, range: Pane.listRange, ideal: Pane.listIdeal, area: area)
                    }
                    Detail().frame(maxWidth: .infinity, maxHeight: .infinity)
                    if let photo {
                        divider(.photo, "Resize photo", width: photo, range: photoRange, ideal: area * Pane.photoIdeal, area: area, sign: -1)
                        TrailingPane().frame(width: photo).clipped()
                    }
                }
                if let strip {
                    divider(.strip, "Resize pages", width: strip, range: stripRange, ideal: Pane.stripIdeal, area: area,
                            sign: -1, axis: .horizontal)
                    NotebookStrip(height: strip).frame(height: strip).clipped()
                }
            }
        }
        .frame(width: size.width, height: size.height)
    }

    /// The pane's width: the drag's proposal (0 while it would collapse) or the stored width, within its limits.
    private func width(_ pane: Pane, stored: CGFloat, in range: ClosedRange<CGFloat>) -> CGFloat {
        guard let drag, drag.pane == pane else { return stored.clamped(to: range) }
        return Pane.collapses(drag.width, in: range) ? 0 : drag.width.clamped(to: range)
    }

    private func divider(_ pane: Pane, _ label: String, width: CGFloat, range: ClosedRange<CGFloat>, ideal: CGFloat,
                         area: CGFloat, sign: CGFloat = 1, axis: Axis = .vertical) -> some View {
        PaneDivider(label: label, width: width, sign: sign, axis: axis) { proposed in
            var t = Transaction()
            t.disablesAnimations = true
            withTransaction(t) { drag = (pane, proposed) }
        } onEnd: {
            guard let proposed = drag?.width else { return }
            if Pane.collapses(proposed, in: range) {
                // The pane is already drawn at 0; hide it without the collapse animation, keeping its width for next time.
                var t = Transaction()
                t.disablesAnimations = true
                withTransaction(t) {
                    switch pane {
                    case .sidebar: model.sidebarShown = false
                    case .list: model.listShown = false
                    case .photo: model.inspectorShown = false
                    case .strip: model.stripShown = false
                    }
                    drag = nil
                }
            } else {
                store(pane, proposed.clamped(to: range), area: area)
                drag = nil
            }
        } onReset: {
            store(pane, ideal, area: area)
        } onAdjust: { delta in
            store(pane, (width + delta).clamped(to: range), area: area)
        }
    }

    private func store(_ pane: Pane, _ width: CGFloat, area: CGFloat) {
        switch pane {
        case .sidebar: sidebarWidth = Double(width)
        case .list: listWidth = Double(width)
        case .photo: photoShare = area > 0 ? Double(width / area) : Pane.photoIdeal
        case .strip: stripHeight = Double(width)
        }
    }
}

/// The trailing pane: the page photo in Review, the day's page photos in Days.
struct TrailingPane: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        switch model.section {
        case .review:
            if let session = model.session { PhotoInspector(session: session) } else {
                StateView(kind: .empty("photo", "No page")).background(Primer.canvasDefault)
            }
        case .days, .notebook:
            if let doc = model.days.first(where: { $0.id == model.selectedDayID }) { DayPhotos(doc: doc) } else { Primer.canvasDefault }
        default:
            EmptyView()
        }
    }
}

extension Section {
    /// Sections with the trailing photo pane.
    var hasPhotoPane: Bool {
        switch self {
        case .review, .days, .notebook: true
        default: false
        }
    }
}

struct Sidebar: View {
    @Environment(AppModel.self) private var model
    @FocusState private var focused: Bool
    /// VoiceOver follows the selected item, as in `SelectList`: the focusable container has no press action.
    @AccessibilityFocusState private var voiceOver: Section?
    @State private var naming = false
    @State private var newName = ""
    /// The notebook row photos are being dragged over.
    @State private var dropTarget: UUID?

    private var order: [Section] { Section.journal + model.notebooks.map { .notebook($0) } + [.settings] }

    var body: some View {
        let ready = model.load.isReady
        let activity = SidebarActivity(model)
        VStack(alignment: .leading, spacing: 0) {
            Label { Text("Nib") } icon: { NibMark().frame(width: 16, height: 16).accessibilityHidden(true) }
                .font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
                .padding(.horizontal, 8).padding(.bottom, 12)
            Button { model.addPages() } label: {
                Label("Add Pages", systemImage: "plus").frame(maxWidth: .infinity)
            }
            .buttonStyle(.primerPrimary)
            .help(model.section.notebook.map { "Add pages to \($0.name) ⌘O" } ?? "Add Pages ⌘O")
            if let progress = activity.progress {
                Button { model.section = .importer } label: {
                    VStack(alignment: .leading, spacing: 5) {
                        Text(progress).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
                        if let fraction = activity.fraction { ProgressBar(value: fraction) }
                    }
                    .padding(.horizontal, 2).padding(.vertical, 4).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.top, 6)
                .help("Show Import")
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isButton)
            }
            GroupHeader(title: "Journal").padding(.horizontal, 8).padding(.top, 18).padding(.bottom, 4)
            item(.review, icon: "tray", badge: ready && !model.reviewPages.isEmpty ? .attention(model.reviewPages.count) : nil)
            item(.days, icon: "calendar", badge: ready && !model.days.isEmpty ? .muted("\(model.days.count)", "\(model.days.count) days") : nil)
            item(.glossary, icon: "text.alignleft", badge: ready && !model.suggestions.isEmpty ? .dot(model.suggestions.count) : nil)
            HStack {
                GroupHeader(title: "Notebooks")
                Spacer()
                Button { newName = ""; naming = true } label: { Image(systemName: "plus").font(.system(size: 11, weight: .semibold)) }
                    .buttonStyle(.primerInvisible).help("New Notebook").accessibilityLabel("New notebook")
            }
            .padding(.leading, 8).padding(.top, 16).padding(.bottom, 2)
            ForEach(model.notebooks) { notebook in
                // Photos dropped on a notebook go into it, whatever Import's notebook is.
                item(.notebook(notebook), icon: "book.closed", detail: ready ? notebookDetail(notebook) : nil)
                    .overlay {
                        if dropTarget == notebook.id {
                            RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.accentSubtle.opacity(0.6))
                                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.accentFg, lineWidth: 2))
                                .allowsHitTesting(false)
                        }
                    }
                    .dropDestination(for: URL.self) { urls, _ in
                        model.importFiles(urls, into: notebook.id)
                        model.section = .importer
                        return true
                    } isTargeted: { on in
                        if on { dropTarget = notebook.id } else if dropTarget == notebook.id { dropTarget = nil }
                    }
            }
            Spacer(minLength: 12)
            ForEach(activity.status, id: \.text) { line in
                Button { model.section = .settings; model.settingsTab = .readers } label: {
                    HStack(spacing: 6) {
                        StatusDot(color: line.color).scaleEffect(0.75)
                        Text(line.text).font(Primer.small).foregroundStyle(Primer.fgMuted).lineLimit(1)
                    }
                    .padding(.horizontal, 10).frame(height: 20).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Settings › Readers")
            }
            item(.settings, icon: "gearshape").padding(.top, activity.status.isEmpty ? 0 : 6)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Primer.canvasSubtle, ignoresSafeAreaEdges: [])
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
        .notebookNamer(isPresented: $naming, name: $newName, target: false)
    }

    /// What a row shows at its trailing edge: amber when it needs you, grey otherwise, a blue dot for suggestions.
    private enum Badge {
        case attention(Int)
        case muted(String, String?)
        case dot(Int)

        var spoken: String {
            switch self {
            case let .attention(n): "\(n) to review"
            case let .muted(text, spoken): spoken ?? text
            case let .dot(n): n == 1 ? "1 suggestion" : "\(n) suggestions"
            }
        }
    }

    private func item(_ section: Section, icon: String, badge: Badge? = nil, detail: String? = nil) -> some View {
        let on = model.section == section
        let shortcut = Section.journal.firstIndex(of: section).map { " ⌘\($0 + 1)" } ?? ""
        return Button { model.section = section; focused = true } label: {
            HStack(spacing: 8) {
                Image(systemName: icon).font(.system(size: 14)).frame(width: 16)
                    .foregroundStyle(on ? Primer.fgDefault : Primer.fgMuted)
                VStack(alignment: .leading, spacing: 1) {
                    Text(section.title).font(on ? Primer.bodyStrong : Primer.body).foregroundStyle(Primer.fgDefault)
                    if let detail { Text(detail).font(Primer.small).foregroundStyle(Primer.fgMuted) }
                }
                .lineLimit(1)
                Spacer(minLength: 4)
                switch badge {
                case let .attention(n): Text("\(n)").font(Primer.smallStrong).foregroundStyle(Primer.attentionFg)
                case let .muted(text, _): Text(text).font(Primer.small).foregroundStyle(Primer.fgMuted)
                case .dot: Circle().fill(Primer.accentFg).frame(width: 7, height: 7)
                case nil: EmptyView()
                }
            }
            .padding(.horizontal, 8)
            .frame(height: detail == nil ? 28 : 40)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(on ? Primer.neutralMuted : .clear))
            .overlay { if on && focused { FocusRing() } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(section.title + shortcut)
        .accessibilityFocused($voiceOver, equals: section)
        .accessibilityAddTraits(on ? [.isSelected] : [])
        .accessibilityValue(badge?.spoken ?? "")
    }

    /// "Sep – Nov · 21 pages": the months of the notebook's reviewed days and its page count.
    // ponytail: scans pages and days per notebook on each sidebar draw; cache in AppModel if notebooks multiply.
    private func notebookDetail(_ notebook: Notebook) -> String {
        let ids = Set(model.pages.filter { $0.notebookID == notebook.id }.map(\.id))
        let pages = ids.count == 1 ? "1 page" : "\(ids.count) pages"
        let dates = model.days.compactMap { doc -> Date? in
            guard case let .day(d) = doc.kind, doc.pageIDs.contains(where: ids.contains) else { return nil }
            return DayFormat.date(d)
        }
        guard let first = dates.min(), let last = dates.max() else { return pages }
        let a = first.formatted(.dateTime.month(.abbreviated)), b = last.formatted(.dateTime.month(.abbreviated))
        return (a == b ? a : "\(a) – \(b)") + " · " + pages
    }
}

/// Reading and box placement: the Import batch (`AppModel.readingProgress`) and who is working now.
struct SidebarActivity {
    var progress: String?
    var fraction: Double?
    var status: [(text: String, color: Color)] = []

    @MainActor init(_ model: AppModel) {
        let preparing = model.queue.count { $0.status == .preparing }
        if let p = model.readingProgress, p.total > 0 {
            // "Reading 15 of 19 · boxes 11"; once every page is read, the boxes still being placed.
            // Only pages waiting for a reader left in line: nothing is being read.
            let stalled = !model.queue.contains { $0.status == .queued || $0.status == .reading }
            let reading = p.read < p.total ? (stalled ? "Waiting for a reader" : "Reading \(p.read + 1) of \(p.total)") : "Boxes \(p.located) of \(p.total)"
            progress = p.read < p.total && p.boxes > 0 ? "\(reading) · boxes \(p.boxes)" : reading
            fraction = Double(p.read < p.total ? p.read : p.located) / Double(p.total)
        } else if preparing > 0 {
            progress = preparing == 1 ? "Preparing 1 photo" : "Preparing \(preparing) photos"
        } else if case let notRead = model.queue.count(where: { $0.status == .waiting }), notRead > 0 {
            // Read on import is off: Import's Read All is one click away.
            progress = notRead == 1 ? "1 page not read" : "\(notRead) pages not read"
        }
        // One line per name: both readers can be the same model.
        var seen = Set<String>()
        status = model.readingWith.filter { seen.insert($0).inserted }.map { ("\($0) reading", Primer.accentFg) }
        if let placing = model.placingWith {
            // "qwen3-vl:8b-instruct" → "Qwen"
            let name = String(placing.prefix { $0.isLetter }).capitalized
            status.append(("\(name.isEmpty ? "Model" : name) placing boxes", Primer.attentionDot))
        }
    }
}

extension Section {
    /// The Journal group in sidebar order; ⌘1–⌘3.
    static let journal: [Section] = [.review, .days, .glossary]

    var notebook: Notebook? { if case let .notebook(n) = self { n } else { nil } }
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
    /// The New Notebook prompt. `target`: new pages go into the notebook it creates; otherwise the notebook opens.
    func notebookNamer(isPresented: Binding<Bool>, name: Binding<String>, target: Bool) -> some View {
        modifier(NotebookNamer(isPresented: isPresented, name: name, target: target))
    }
}

private struct NotebookNamer: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var isPresented: Bool
    @Binding var name: String
    let target: Bool

    func body(content: Content) -> some View {
        content.alert("New Notebook", isPresented: $isPresented) {
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Create") { model.createNotebook(name, target: target) }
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
            return ("Page \(pageNumber(s.page))", [notebookName(s.page), s.dateRange].compactMap { $0 }.joined(separator: " · "))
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

    /// No toolbar backdrop: it drew an empty grey band above the panes.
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
