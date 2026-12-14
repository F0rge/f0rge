import AppKit
import NibCore
import SwiftUI
import UniformTypeIdentifiers

/// Import: where new pages go, then one section per import (newest first) with a row per photo or page, showing how
/// far each has got: Prepare · Read · Place words.
struct ImportView: View {
    @Environment(AppModel.self) private var model
    @State private var targeted = false
    @State private var confirm: PageID?

    var body: some View {
        let line = model.readingLine
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 8) {
                    Text("Add to").font(Primer.body).foregroundStyle(Primer.fgMuted)
                    Menu {
                        Picker("Notebook", selection: Binding(get: { model.currentNotebookID }, set: { model.setNotebook($0) })) {
                            ForEach(model.notebooks) { Text($0.name).tag($0.id) }
                        }
                        .pickerStyle(.inline).labelsHidden()
                        Divider()
                        Button("New Notebook…") { model.libraryPrompts.nameNotebook(importTarget: true) }
                    } label: {
                        Label(model.currentNotebook?.name ?? "Notebook", systemImage: "book.closed")
                    }
                    .menuStyle(.button)
                    .buttonStyle(PrimerButtonStyle(height: 32, capsule: true))
                    .tint(Primer.fgDefault)
                    .fixedSize()
                    .help("The notebook new pages go into")
                    .accessibilityLabel("Add to notebook")
                    .accessibilityValue(model.currentNotebook?.name ?? "")
                    Spacer(minLength: 8)
                    Button("Choose Photos…") { model.showImporter = true }.buttonStyle(PrimerButtonStyle(height: 32))
                        .help("Photos or folders of photos ⌘O")
                    Button("Take Photo with iPhone") { ContinuityCamera.showMenu() }.buttonStyle(PrimerButtonStyle(kind: .primary, height: 32))
                        .help("Continuity Camera")
                }

                ReaderDestinations()

                if let left = model.lastSplit.first?.page, let right = model.lastSplit.last?.page {
                    let book = model.notebookName(left).map { " in \($0)" } ?? ""
                    Flash(tone: .success, icon: "checkmark.circle",
                          text: "Split updated for pages \(model.pageNumber(left)) and \(model.pageNumber(right))\(book).") {
                        Button("Undo Split") { model.undoSplit() }.buttonStyle(.primer)
                            .disabled(!model.recutting.isEmpty)
                    }
                }

                VStack(spacing: 6) {
                    Image(systemName: "camera").font(.system(size: 24, weight: .light)).accessibilityHidden(true)
                    Text("Drop photos or folders here")
                    Text("They go into \(model.currentNotebook?.name ?? "the notebook"), in file-name order.").font(Primer.small)
                }
                .font(Primer.body)
                .foregroundStyle(Primer.fgMuted)
                .frame(maxWidth: .infinity)
                .padding(.vertical, model.batches.isEmpty ? 40 : 18)
                .background(RoundedRectangle(cornerRadius: Primer.radius).fill(targeted ? Primer.accentSubtle : Primer.canvasSubtle))
                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(targeted ? Primer.accentFg : Primer.borderDefault, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
                .dropDestination(for: URL.self) { urls, _ in
                    model.importFiles(urls)
                    return true
                } isTargeted: { targeted = $0 }
                .accessibilityElement(children: .combine)

                // Only when nothing else is in line: the next page read puts these back in line anyway.
                let offline = model.queue.filter(\.status.isOffline)
                if !offline.isEmpty, !model.queue.contains(where: { $0.status == .queued || $0.status == .reading }) {
                    Flash(tone: .attention, icon: "exclamationmark.triangle",
                          text: offline.count == 1 ? "1 page is waiting for a reader." : "\(offline.count) pages are waiting for a reader.") {
                        Button("Retry") { model.retryOffline() }.buttonStyle(.primer)
                    }
                }

                ForEach(model.batches.reversed()) { batch in
                    BatchSection(batch: batch, rows: model.queue.filter { $0.batchID == batch.id }, line: line, confirm: $confirm)
                }
            }
            .padding(.horizontal, 24).padding(.vertical, 20)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Primer.canvasDefault)
        .confirmationDialog(confirm.flatMap(model.page).map { "Read Page \(model.pageNumber($0)) again?" } ?? "Read this page again?",
                            isPresented: Binding(get: { confirm != nil }, set: { if !$0 { confirm = nil } }),
                            titleVisibility: .visible, presenting: confirm) { id in
            Button("Read Again") { model.readAgain(id) }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("Its reading, fixes and word boxes are dropped and it is read afresh. Notes stay.")
        }
    }
}

/// One import: what, when and where to, overall progress, and its rows.
struct BatchSection: View {
    @Environment(AppModel.self) private var model
    let batch: ImportBatch
    let rows: [ImportItem]
    let line: [PageID: Int]
    @Binding var confirm: PageID?

    var body: some View {
        let progress = model.progress(batch, rows: rows, line: line)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                (Text(model.batchCount(batch, rows: rows)).font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
                    + Text(" · " + model.batchDetail(batch)).font(Primer.body).foregroundStyle(Primer.fgMuted))
                    .lineLimit(1)
                Spacer(minLength: 8)
                if rows.contains(where: { $0.status == .waiting && !model.recutting.contains($0.id) }) {
                    Button("Read All") { model.readBatch(batch.id) { $0 == .waiting } }.buttonStyle(.primer)
                        .help("Read the pages not read yet (Read on import is off)")
                }
                if rows.contains(where: { $0.status.isFailed }) {
                    Button("Retry Failed") { model.readBatch(batch.id) { $0.isFailed } }.buttonStyle(.primer)
                }
                if !rows.isEmpty, rows.allSatisfy({ $0.status == .ready || $0.status.isImportFailed }) {
                    Button("Clear") { model.clearBatch(batch.id) }.buttonStyle(.primerInvisible)
                        .help("Remove these rows from Import; the pages stay")
                }
            }
            VStack(alignment: .leading, spacing: 5) {
                Text(progress.text).font(Primer.small).foregroundStyle(Primer.fgMuted)
                ProgressBar(value: progress.fraction)
            }
            .accessibilityElement(children: .combine)
            LazyVStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.id) { i, item in
                    ImportRow(item: item, ahead: line[item.id], confirm: $confirm)
                        .overlay(alignment: .top) { if i > 0 { Rectangle().fill(Primer.borderDefault).frame(height: 1) } }
                }
            }
            .primerBox()
        }
        .accessibilityElement(children: .contain)
    }
}

/// A photo being cut, or a page: thumbnail, "Page N", where it came from, the three steps and what it is doing now.
struct ImportRow: View {
    @Environment(AppModel.self) private var model
    let item: ImportItem
    /// Pages ahead of it in line for reading; nil when it is not in line.
    let ahead: Int?
    @Binding var confirm: PageID?
    @State private var thumbnail: NSImage?

    var body: some View {
        let page = model.page(item.id), recut = model.recutting.contains(item.id)
        HStack(spacing: 12) {
            Group {
                if let thumbnail {
                    Image(nsImage: thumbnail).resizable().aspectRatio(contentMode: .fill)
                } else {
                    Primer.canvasSubtle.overlay {
                        if page == nil { Image(systemName: "photo").foregroundStyle(Primer.fgSubtle) }
                    }
                }
            }
            .frame(width: 40, height: 56)
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault))
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(page.map { "Page \(model.pageNumber($0))" } ?? item.file ?? "Photo").font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
                if let detail = detail(page) { Text(detail).font(Primer.small).foregroundStyle(Primer.fgMuted) }
                if item.status == .reading, let trace = model.readTraces[item.id], trace.phase != .done, let thought = trace.latestSentence {
                    Text(thought).font(Primer.small).foregroundStyle(Primer.fgMuted)
                }
            }
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)

            VStack(alignment: .trailing, spacing: 5) {
                status(page)
                ImportSteps(current: step(page), stuck: stuck)
            }
            .font(Primer.small)

            Group {
                switch item.status {
                case .waiting where !recut: Button("Read") { model.retry(item.id) }.buttonStyle(.primer)
                case .offline, .failed: Button("Retry") { model.retry(item.id) }.buttonStyle(.primer)
                case .importFailed: Button("Dismiss") { model.dismissItem(item.id) }.buttonStyle(.primer)
                case .ready where page?.status == .toReview: Button("Review") { review() }.buttonStyle(.primer)
                default: EmptyView()
                }
            }
            .frame(minWidth: 72, alignment: .trailing)

            Menu { actions(page) } label: { Image(systemName: "ellipsis") }
                .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.primerInvisible).fixedSize()
                .opacity(page == nil && !item.status.isImportFailed ? 0 : 1)
                .disabled(page == nil && !item.status.isImportFailed)
                .accessibilityLabel("More")
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .contentShape(Rectangle())
        .contextMenu { actions(page) }
        .accessibilityElement(children: .contain)
        .task(id: "\(item.id)-\(item.revision)-\(page != nil)") {
            guard let url = page.flatMap(model.imageURL) else { return }
            thumbnail = await Task.detached { (try? PageImaging.load(url, maxEdge: 160)).map { NSImage(cgImage: $0, size: .zero) } }.value
        }
    }

    /// The photo's file name (this launch) and which half of a spread it is; for a photo that failed, why.
    private func detail(_ page: PageRecord?) -> String? {
        if case let .importFailed(message) = item.status { return message }
        let side = page?.side.map { $0 == 0 ? "left page" : "right page" }
        let parts = [page == nil ? nil : item.file, side].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    @ViewBuilder private func status(_ page: PageRecord?) -> some View {
        switch item.status {
        case .preparing:
            Text(item.id == model.cuttingID ? "Preparing…" : "Waiting to prepare").foregroundStyle(Primer.fgMuted)
        case .importFailed(let message):
            Text("Couldn't import").foregroundStyle(Primer.dangerFg).help(message)
        case .queued:
            Text(ahead.map { $0 == 0 ? "Next" : "Waiting · \($0) ahead" } ?? "Waiting").foregroundStyle(Primer.fgMuted)
        case .waiting where model.recutting.contains(item.id):
            Text("Cutting again…").foregroundStyle(Primer.fgMuted)
        case .waiting:
            Text("Not read").foregroundStyle(Primer.fgMuted).help("Read on import is off")
        case .reading:
            let phase = model.readTraces[item.id]?.phase
            let who = phase == .thinking ? "Thinking" : phase == .writing ? "Writing"
                : model.readingWith.isEmpty ? "Reading" : "Reading with " + ListFormatter.localizedString(byJoining: Array(Set(model.readingWith)).sorted())
            // A live timer: counts up from the start without redrawing the row.
            (Text(who + " · ") + Text(item.started ?? .now, style: .timer)).foregroundStyle(Primer.accentFg).monospacedDigit()
        case .offline:
            Text("Waiting for a reader").foregroundStyle(Primer.attentionText)
        case .failed(let message):
            Text("Couldn't read").foregroundStyle(Primer.dangerFg).help(message)
        case .ready:
            if page?.status == .reviewed {
                Text("Reviewed").foregroundStyle(Primer.successFg)
            } else if let locating = model.locating, locating.id == item.id, locating.total > 0 {
                Text("Placing words \(min(locating.done + 1, locating.total)) of \(locating.total)").foregroundStyle(Primer.accentFg)
            } else if model.locating?.id == item.id {
                Text("Placing words…").foregroundStyle(Primer.accentFg)
            } else {
                Text("Ready").foregroundStyle(Primer.successFg)
            }
        }
    }

    /// The current step's colour when it is not moving on its own: failed in red, waiting for a reader in amber.
    private var stuck: Color? {
        switch item.status {
        case .importFailed, .failed: Primer.dangerFg
        case .offline: Primer.attentionDot
        default: nil
        }
    }

    /// 0 Prepare, 1 Read, 2 Place words, 3 all done.
    private func step(_ page: PageRecord?) -> Int {
        if model.recutting.contains(item.id) { return 0 }
        switch item.status {
        case .preparing, .importFailed: return 0
        case .queued, .waiting, .reading, .offline, .failed: return 1
        case .ready:
            if page?.status == .reviewed { return 3 }
            switch model.boxStatus(item.id) {
            case .pending?, .waitingForOllama?: return 2
            default: return 3 // placed, Off, or could not be placed: nothing more happens on its own
            }
        }
    }

    private func review() {
        model.section = .review
        model.select(page: item.id)
    }

    @ViewBuilder private func actions(_ page: PageRecord?) -> some View {
        if let page {
            if page.status == .toReview, !model.recutting.contains(page.id) { Button("Review") { review() } }
            switch item.status {
            case .waiting where !model.recutting.contains(item.id): Button("Read") { model.retry(item.id) }
            case .failed, .offline: Button("Retry") { model.retry(item.id) }
            default: EmptyView()
            }
            Button("Show Reasoning…") { model.reasoningPageID = page.id }.disabled(model.readTraces[page.id] == nil)
            if model.canReadAgain(page.id) { Button("Read Again…") { confirm = page.id } }
            if model.canAdjustSplit(page.id) { Button("Adjust Split…") { model.splitPageID = page.id } }
            Divider()
            PageActions(model: model, page: page)
                .disabled(item.status == .reading || model.recutting.contains(page.id))
        } else if item.status.isImportFailed {
            Button("Dismiss") { model.dismissItem(item.id) }
        }
    }
}

/// Prepare · Read · Place words: done in green, the current step in blue (`stuck`: its own colour), later ones grey.
struct ImportSteps: View {
    var current: Int
    var stuck: Color?
    private static let names = ["Prepare", "Read", "Place words"]

    var body: some View {
        HStack(spacing: 3) {
            ForEach(0..<3, id: \.self) { i in
                Capsule().fill(i < current ? Primer.successFg : i == current ? stuck ?? Primer.accentFg : Primer.neutralMuted).frame(width: 18, height: 4)
            }
        }
        .help(Self.names.joined(separator: " · "))
        .accessibilityElement()
        .accessibilityLabel(current >= 3 ? "Done" : "Step \(current + 1) of 3, \(Self.names[current])")
    }
}

extension AppModel {
    /// Pages in line for reading (queued or reading) and how many are ahead of each: pages are read in journal order.
    var readingLine: [PageID: Int] {
        let line = queue.filter { $0.status == .queued || $0.status == .reading }.compactMap { page($0.id) }.sorted { $0.order < $1.order }
        return Dictionary(line.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { a, _ in a })
    }

    /// "77 photos", or "59 pages" for pages left unread or cut again.
    func batchCount(_ batch: ImportBatch, rows: [ImportItem]) -> String {
        batch.photos > 0 ? (batch.photos == 1 ? "1 photo" : "\(batch.photos) photos") : (rows.count == 1 ? "1 page" : "\(rows.count) pages")
    }

    /// "Today 18:54 → Previous Notebook", "Earlier import → Notebook 1".
    func batchDetail(_ batch: ImportBatch) -> String {
        let name = notebooks.first { $0.id == batch.notebookID }?.name ?? "Notebook"
        guard let d = batch.started else { return "Earlier import → \(name)" }
        let calendar = Calendar.current
        let day = calendar.isDateInToday(d) ? "Today" : calendar.isDateInYesterday(d) ? "Yesterday" : d.formatted(.dateTime.day().month(.abbreviated))
        return "\(day) \(d.formatted(date: .omitted, time: .shortened)) → \(name)"
    }

    /// The batch's line and bar: photos cut, then pages read, with the time left once a page was read this launch.
    func progress(_ batch: ImportBatch, rows: [ImportItem], line: [PageID: Int]) -> (text: String, fraction: Double) {
        let preparing = rows.count { $0.status == .preparing }
        if preparing > 0 {
            let cut = batch.photos - preparing
            return ("Preparing \(min(cut + 1, batch.photos)) of \(batch.photos)", Double(cut) / Double(max(batch.photos, 1)))
        }
        let pages = rows.filter { !$0.status.isImportFailed }, unusable = rows.count - pages.count
        let read = pages.count { $0.status == .ready }
        var parts: [String] = []
        if !pages.isEmpty { parts.append(read == pages.count ? "All \(read) read" : "\(read) of \(pages.count) read") }
        // Pages read before this batch's last one in line, at this launch's mean time per page.
        if let last = rows.compactMap({ line[$0.id] }).max(), !readDurations.isEmpty {
            parts.append(Self.timeLeft(readDurations.reduce(0, +) / Double(readDurations.count) * Double(last + 1)))
        }
        let notRead = pages.count { $0.status == .waiting }, failed = pages.count { $0.status.isFailed }
        if notRead > 0 { parts.append("\(notRead) not read") }
        if failed > 0 { parts.append("\(failed) couldn't be read") }
        if unusable > 0 { parts.append(unusable == 1 ? "1 photo couldn't be imported" : "\(unusable) photos couldn't be imported") }
        return (parts.joined(separator: " · "), pages.isEmpty ? 1 : Double(read) / Double(pages.count))
    }

    static func timeLeft(_ seconds: Double) -> String {
        if seconds < 60 { return "less than a minute left" }
        if seconds < 3600 { return "about \(Int((seconds / 60).rounded())) min left" }
        return "about \(Int((seconds / 3600).rounded())) h left"
    }
}

/// Where a spread is cut into two pages: drag the line or use the slider.
struct SplitSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let pageID: PageID
    @State private var split = 0.5
    @State private var confirming = false
    @State private var failed = false
    @State private var image: NSImage?

    var body: some View {
        VStack(spacing: 14) {
            Text("Adjust Split").font(Primer.bodyStrong)
            Group {
                if let image {
                    Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
                        .overlay {
                            GeometryReader { geo in
                                Rectangle().fill(Primer.accentFg).frame(width: 2).position(x: geo.size.width * split, y: geo.size.height / 2)
                                    .frame(height: geo.size.height)
                                Color.clear.contentShape(Rectangle())
                                    // A zero width while laid out would make NaN, which traps when the spread is cut.
                                    .gesture(DragGesture(minimumDistance: 0).onChanged {
                                        guard geo.size.width > 0 else { return }
                                        split = min(max($0.location.x / geo.size.width, 0.1), 0.9)
                                    })
                            }
                        }
                } else if failed {
                    Text("The original photo couldn’t be opened. Both pages are unchanged.").font(Primer.body)
                } else {
                    ProgressView().frame(height: 300)
                }
            }
            .frame(maxHeight: 420)
            Slider(value: $split, in: 0.1...0.9).accessibilityLabel("Split position").disabled(image == nil)
            Text("Changing the split replaces the readings, corrections and line edits on both pages. Notes stay.")
                .font(Primer.body).foregroundStyle(Primer.fgMuted).fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.buttonStyle(.primer).keyboardShortcut(.cancelAction)
                Button("Split…") { confirming = true }
                    .buttonStyle(.primerPrimary)
                    .disabled(image == nil || !model.canAdjustSplit(pageID, to: split))
                    .confirmationDialog("Replace both pages’ readings and edits?", isPresented: $confirming, titleVisibility: .visible) {
                        Button("Split Both Pages", role: .destructive) {
                            if model.adjustSplit(pageID, to: split) != nil { dismiss() }
                        }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text("Notes stay. You can undo the most recent split in Import before editing either page or quitting Nib.")
                    }
            }
        }
        .padding(18)
        .frame(width: 560)
        .task {
            guard let page = model.page(pageID), let original = page.sourceImage, let images = model.services?.images else { failed = true; return }
            split = page.splitFraction ?? 0.5
            let turns = page.quarterTurns
            let data = try? await Task.detached { try PhotoImport.preview(original: original, quarterTurns: turns, library: images) }.value

            image = data.flatMap(NSImage.init(data:))
            failed = image == nil
        }
    }
}

/// The "Take Photo with iPhone" button pops up the system's Import from iPhone menu that
/// ImportFromDevicesCommands adds to the File menu.
// ponytail: AppKit has no public trigger for Continuity Camera; this finds the menu item by its identifier.
@MainActor
enum ContinuityCamera {
    static func showMenu() {
        guard let item = find(NSApp.mainMenu), let menu = item.submenu ?? item.menu else {
            NSSound.beep()
            return
        }
        menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    private static func find(_ menu: NSMenu?) -> NSMenuItem? {
        for item in menu?.items ?? [] {
            if item.identifier == NSMenuItem.importFromDeviceIdentifier { return item }
            if let found = find(item.submenu) { return found }
        }
        return nil
    }
}
