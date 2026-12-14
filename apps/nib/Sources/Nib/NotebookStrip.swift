import AppKit
import NibCore
import SwiftUI

/// The bottom pane under Days: every reviewed page of the notebook in reading order, the page you are reading
/// selected. Click a page to read it; drag one (or ⌥← ⌥→) to change the reading order, which Days follows. ⌘Z undoes.
struct NotebookStrip: View {
    @Environment(AppModel.self) private var model
    /// The pane's height; the thumbnails fill it.
    let height: CGFloat
    @State private var organizer = false
    @State private var afterOrganizer: (() -> Void)?
    @State private var dragging: PageID?
    @State private var dropMarker: DropMarker?
    /// Where the tiles and the scroll viewports are, for dragging. A plain reference, not state: the frames change on
    /// every scroll frame and nothing drawn depends on them.
    @State private var geometry = Geometry()
    @State private var edge = 0
    @State private var hoverTarget: Target?
    @State private var scrollRequest: Target?
    @State private var lastDrop = Date.distantPast
    @FocusState private var focused: Target?
    /// Whether ⌘Z would undo a page move; the undo stack is not observable, so this follows its notifications.
    @State private var canUndoMove = false

    private struct Target: Hashable, Sendable {
        let page: PageID
        let grid: Bool
    }

    private final class Geometry {
        var bounds: [Bool: CGRect] = [:]
        var tiles: [Target: CGRect] = [:]
    }

    private struct DropMarker: Equatable {
        let target: PageID
        let after: Bool
    }

    private struct TileFrames: PreferenceKey {
        static let defaultValue: [Target: CGRect] = [:]
        static func reduce(value: inout [Target: CGRect], nextValue: () -> [Target: CGRect]) {
            value.merge(nextValue(), uniquingKeysWith: { _, latest in latest })
        }
    }

    var body: some View {
        let pages = model.stripPages
        if !pages.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    GroupHeader(title: "Pages")
                    if let index = pages.firstIndex(where: { $0.id == model.journalPageID }) {
                        Text("\(index + 1) of \(pages.count)").font(Primer.small).foregroundStyle(Primer.fgMuted).monospacedDigit()
                    }
                    Spacer(minLength: 4)
                    Button { model.undoManager?.undo() } label: { Image(systemName: "arrow.uturn.backward") }
                        .buttonStyle(.primerInvisible)
                        .disabled(!canUndoMove)
                        .help("Undo Move ⌘Z").accessibilityLabel("Undo move")
                    if let page = model.activeLibraryPage {
                        ActionsMenu(label: "Manage Page \(model.pageNumber(page))") { PageActions(model: model, page: page) }
                    }
                    Button("All Pages…") { organizer = true }.buttonStyle(.primer)
                }
                .frame(height: 24)
                ScrollViewReader { reader in
                    ScrollView(.horizontal) {
                        LazyHStack(spacing: 5) {
                            ForEach(pages) { tile($0, grid: false).id($0.id) }
                        }
                        .padding(.horizontal, 3).padding(.bottom, 3)
                    }
                    .frame(maxHeight: .infinity)
                    .background { viewport(grid: false) }
                    .onPreferenceChange(TileFrames.self) { readFrames($0, grid: false) }
                    .simultaneousGesture(dragGesture(grid: false))
                    .accessibilityLabel("Notebook pages in reading order")
                    .task(id: model.journalPageID) {
                        guard let id = model.journalPageID else { return }
                        await Task.yield()
                        reader.scrollTo(id, anchor: .center)
                        // The first jump can materialize lazy tiles after the proxy resolves its target.
                        try? await Task.sleep(for: .milliseconds(120))
                        guard !Task.isCancelled, dragging == nil else { return }
                        let tile = geometry.tiles[Target(page: id, grid: false)]
                        if let tile, geometry.bounds[false]?.contains(tile) == true { return }
                        reader.scrollTo(id)
                    }
                    .onChange(of: focused) { _, target in
                        if let target, !target.grid { reader.scrollTo(target.page) }
                    }
                    .onChange(of: scrollRequest) { _, target in
                        if let target, !target.grid { reader.scrollTo(target.page, anchor: edge < 0 ? .leading : .trailing) }
                    }
                }
            }
            .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 4)
            .frame(maxHeight: .infinity, alignment: .top)
            .background(Primer.canvasSubtle)
            .task(id: edge) {
                while edge != 0, !Task.isCancelled {
                    try? await Task.sleep(for: .milliseconds(130))
                    if !Task.isCancelled { stepDragScroll() }
                }
            }
            .sheet(isPresented: $organizer, onDismiss: {
                resetDrag()
                afterOrganizer?()
                afterOrganizer = nil
            }) { allPages }
            .onAppear(perform: updateUndo)
            .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerCheckpoint)) { _ in updateUndo() }
            .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidCloseUndoGroup)) { _ in updateUndo() }
            .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidUndoChange)) { _ in updateUndo() }
            .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidRedoChange)) { _ in updateUndo() }
        }
    }

    private var allPages: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("All pages").font(Primer.title)
                    let notebook = model.stripPages.first.flatMap { p in model.notebooks.first { $0.id == p.notebookID } }
                    Text([notebook?.name, "\(model.stripPages.count) pages"].compactMap { $0 }.joined(separator: " · "))
                        .font(Primer.small).foregroundStyle(Primer.fgMuted)
                }
                Spacer()
                Button("Undo Move") { model.undoManager?.undo() }.buttonStyle(.primer)
                    .disabled(!canUndoMove)
                Button("Done") { organizer = false }.buttonStyle(.primer)
            }
            .padding(16)
            Divider()
            ScrollViewReader { reader in
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 72), spacing: 9)], spacing: 9) {
                        ForEach(model.stripPages) { tile($0, grid: true).id($0.id) }
                    }
                    .padding(15)
                }
                .background { viewport(grid: true) }
                .onPreferenceChange(TileFrames.self) { readFrames($0, grid: true) }
                .simultaneousGesture(dragGesture(grid: true))
                .accessibilityLabel("All notebook pages")
                .onChange(of: focused) { _, target in
                    if let target, target.grid { reader.scrollTo(target.page) }
                }
                .onAppear {
                    if let id = model.journalPageID { reader.scrollTo(id) }
                }
                .onChange(of: scrollRequest) { _, target in
                    if let target, target.grid { reader.scrollTo(target.page, anchor: edge < 0 ? .top : .bottom) }
                }
            }
            Divider()
            Text("Drag to reorder · ⌥← or ⌥→ moves the focused page")
                .font(Primer.small).foregroundStyle(Primer.fgMuted).padding(12)
        }
        .frame(minWidth: 430, idealWidth: 680, minHeight: 300, idealHeight: 570)
        .background(Primer.canvasDefault)
    }

    private func tile(_ page: PageRecord, grid: Bool) -> some View {
        // In the strip the thumbnail takes the pane's height less the header, number and padding; a page is ~0.72 wide.
        let thumb = grid ? CGSize(width: 41, height: 57) : CGSize(width: max(29, (height - 72) * 0.72), height: max(40, height - 72))
        let width = grid ? 72 : thumb.width + 23
        let selected = model.journalPageID == page.id
        let target = Target(page: page.id, grid: grid)
        let open = {
            model.jumpToJournalPage(page.id)
            if grid { organizer = false }
        }
        return Button {
            guard Date().timeIntervalSince(lastDrop) > 0.18 else { return }
            open()
        } label: {
            VStack(spacing: 3) {
                PagePhoto(url: model.imageURL(page), maxEdge: 320)
                    .frame(width: thumb.width, height: thumb.height)
                    .accessibilityHidden(true)
                Text("\(model.pageNumber(page))").font(Primer.small).monospacedDigit()
            }
            .frame(width: width).padding(.vertical, 4)
            .foregroundStyle(selected ? Primer.accentFg : Primer.fgMuted)
            .background(RoundedRectangle(cornerRadius: Primer.radius).fill(selected ? Primer.accentSubtle : .clear))
            .overlay {
                RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(selected ? Primer.accentMuted : .clear)
            }
            .overlay(alignment: dropMarker?.after == true ? .trailing : .leading) {
                if dropMarker?.target == page.id { Rectangle().fill(Primer.accentFg).frame(width: 3) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            PageActions(model: model, page: page) { action in
                if grid {
                    afterOrganizer = action
                    organizer = false
                } else { action() }
            }
        }
        .opacity(dragging == page.id ? 0.55 : 1)
        .background {
            GeometryReader { geo in Color.clear.preference(key: TileFrames.self, value: [target: geo.frame(in: .global)]) }
        }
        .focusable()
        .focused($focused, equals: Target(page: page.id, grid: grid))
        .onKeyPress(keys: [.leftArrow, .rightArrow]) { press in
            let delta = press.key == .leftArrow ? -1 : 1
            if press.modifiers.contains(.option) { move(page.id, delta: delta) }
            else if let id = neighbor(of: page.id, delta: delta) { focused = Target(page: id, grid: grid) }
            return .handled
        }
        .onKeyPress(keys: [.return, .space]) { _ in open(); return .handled }
        .accessibilityLabel("Page \(model.pageNumber(page))")
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityAction(named: Text("Move Earlier")) { move(page.id, delta: -1) }
        .accessibilityAction(named: Text("Move Later")) { move(page.id, delta: 1) }
        .help("Page \(model.pageNumber(page)) · Drag to reorder")
    }

    private func dragGesture(grid: Bool) -> some Gesture {
        DragGesture(minimumDistance: 6, coordinateSpace: .global)
            .onChanged { value in
                if dragging == nil {
                    dragging = geometry.tiles.first { $0.key.grid == grid && $0.value.contains(value.startLocation) }?.key.page
                }
                guard dragging != nil else { return }
                updateDrop(at: value.location, in: grid)
            }
            .onEnded { value in
                guard let source = dragging else { return }
                lastDrop = .now
                updateDrop(at: value.location, in: grid)
                if let marker = dropMarker { model.moveJournalPage(source, relativeTo: marker.target, after: marker.after) }
                resetDrag()
            }
    }

    private func viewport(grid: Bool) -> some View {
        GeometryReader { geo in
            let rect = geo.frame(in: .global)
            Color.clear.onChange(of: rect, initial: true) { _, rect in geometry.bounds[grid] = rect }
        }
    }

    private func updateDrop(at point: CGPoint, in grid: Bool) {
        guard let viewport = geometry.bounds[grid], viewport.contains(point) else { dropMarker = nil; edge = 0; return }
        let leading = grid ? point.y - viewport.minY : point.x - viewport.minX
        let trailing = grid ? viewport.maxY - point.y : viewport.maxX - point.x
        edge = leading < 24 ? -1 : trailing < 24 ? 1 : 0
        let candidates = geometry.tiles.filter { $0.key.grid == grid && $0.value.intersects(viewport) }
        let closest = candidates.min { lhs, rhs in
            hypot(lhs.value.midX - point.x, lhs.value.midY - point.y) < hypot(rhs.value.midX - point.x, rhs.value.midY - point.y)
        }
        if let closest {
            hoverTarget = closest.key
            dropMarker = DropMarker(target: closest.key.page, after: point.x >= closest.value.midX)
        } else {
            hoverTarget = nil
            dropMarker = nil
        }
    }

    private func stepDragScroll() {
        guard let hoverTarget, let viewport = geometry.bounds[hoverTarget.grid] else { return }
        let pages = model.stripPages
        let visible = pages.indices.filter {
            geometry.tiles[Target(page: pages[$0].id, grid: hoverTarget.grid)]?.intersects(viewport) == true
        }
        guard let boundary = edge < 0 ? visible.first : visible.last else { return }
        let next = boundary + edge
        if pages.indices.contains(next) {
            scrollRequest = Target(page: pages[next].id, grid: hoverTarget.grid)
        }
    }

    private func readFrames(_ frames: [Target: CGRect], grid: Bool) {
        geometry.tiles = geometry.tiles.filter { $0.key.grid != grid }.merging(frames) { _, latest in latest }
    }

    private func neighbor(of id: PageID, delta: Int) -> PageID? {
        let pages = model.stripPages
        guard let index = pages.firstIndex(where: { $0.id == id }), pages.indices.contains(index + delta) else { return nil }
        return pages[index + delta].id
    }

    private func move(_ id: PageID, delta: Int) {
        if let target = neighbor(of: id, delta: delta) { model.moveJournalPage(id, relativeTo: target, after: delta > 0) }
    }

    private func updateUndo() {
        let undo = model.undoManager
        canUndoMove = undo?.canUndo == true && undo?.undoActionName == "Move Page"
    }

    private func resetDrag() {
        dragging = nil
        dropMarker = nil
        hoverTarget = nil
        edge = 0
        scrollRequest = nil
    }
}
