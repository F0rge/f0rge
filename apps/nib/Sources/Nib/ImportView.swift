import AppKit
import NibCore
import SwiftUI
import UniformTypeIdentifiers

struct ImportView: View {
    @Environment(AppModel.self) private var model
    @State private var targeted = false

    var body: some View {
        @Bindable var model = model
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 8) {
                    Spacer()
                    Button("Choose Folder…") { model.showImporter = true }.buttonStyle(PrimerButtonStyle(height: 32))
                    Button("Take Photo with iPhone") { ContinuityCamera.showMenu() }.buttonStyle(PrimerButtonStyle(kind: .primary, height: 32))
                        .help("Continuity Camera")
                }

                VStack(spacing: 8) {
                    Image(systemName: "camera").font(.system(size: 28, weight: .light)).accessibilityHidden(true)
                    Text("Drop photos here")
                }
                .font(Primer.body)
                .foregroundStyle(Primer.fgMuted)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 40)
                .background(RoundedRectangle(cornerRadius: Primer.radius).fill(targeted ? Primer.accentSubtle : Primer.canvasSubtle))
                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(targeted ? Primer.accentFg : Primer.borderDefault, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
                .dropDestination(for: URL.self) { urls, _ in
                    model.importFiles(urls)
                    return true
                } isTargeted: { targeted = $0 }
                .accessibilityLabel("Drop photos here")

                let offline = model.queue.filter(\.status.isOffline)
                if !offline.isEmpty {
                    Flash(tone: .attention, icon: "exclamationmark.triangle", text: "No reader is available. \(offline.count) \(offline.count == 1 ? "page waits" : "pages wait").") {
                        Button("Retry") { model.retryOffline() }.buttonStyle(.primer)
                    }
                }

                if model.importing > 0 {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        PrimerLabel(text: "Importing \(model.importing)")
                    }
                }

                if !model.queue.isEmpty {
                    VStack(spacing: 0) {
                        ForEach(Array(model.queue.enumerated()), id: \.element.id) { i, item in
                            QueueRow(item: item)
                                .overlay(alignment: .top) { if i > 0 { Rectangle().fill(Primer.borderDefault).frame(height: 1) } }
                        }
                    }
                    .primerBox()
                }
            }
            .padding(.horizontal, 24).padding(.vertical, 20)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Primer.canvasDefault)
        // Continuity Camera (File › Import from iPhone) delivers here.
        .importsItemProviders([.image]) { [model] providers in
            for provider in providers {
                let type = provider.registeredContentTypes.first { $0.conforms(to: .image) } ?? .jpeg
                _ = provider.loadDataRepresentation(for: type) { data, _ in
                    guard let data else { return }
                    Task { @MainActor in model.importImageData(data, type: type) }
                }
            }
            return true
        }

        .fileImporter(isPresented: $model.showImporter, allowedContentTypes: [.folder, .image], allowsMultipleSelection: true) { result in
            if case let .success(urls) = result { model.importFiles(urls) }
        }
    }
}

struct QueueRow: View {
    @Environment(AppModel.self) private var model
    let item: ImportItem
    @State private var thumbnail: NSImage?

    var body: some View {
        let page = model.page(item.id)
        HStack(spacing: 12) {
            Group {
                if let thumbnail {
                    Image(nsImage: thumbnail).resizable().aspectRatio(contentMode: .fill)
                } else {
                    Primer.canvasSubtle
                }
            }
            .frame(width: 40, height: 56)
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault))
            .accessibilityHidden(true)

            Text(page.map { "Page \($0.order)" } ?? "Page").font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
                .frame(maxWidth: .infinity, alignment: .leading)
            if model.canAdjustSplit(item.id) {
                Button("Adjust Split…") { model.splitPageID = item.id }.buttonStyle(.primerInvisible)
            }
            switch item.status {
            case .queued:
                PrimerLabel(text: "Queued")
            case .reading:
                ProgressView().controlSize(.small)
                PrimerLabel(text: "Reading")
            case .waiting:
                Button("Read") { model.retry(item.id) }.buttonStyle(.primer)
            case .ready:
                Button("Review") {
                    model.section = .review
                    model.select(page: item.id)
                }
                .buttonStyle(.plain).foregroundStyle(Primer.accentFg).font(.system(size: 14, weight: .medium))
            case .offline:
                PrimerLabel(text: "Offline", tone: .attention)
                Button("Retry") { model.retry(item.id) }.buttonStyle(.primer)
            case let .failed(message):
                PrimerLabel(text: "Error", tone: .danger).help(message)
                Button("Retry") { model.retry(item.id) }.buttonStyle(.primer)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .accessibilityElement(children: .contain)
        .task(id: "\(item.id)-\(item.revision)") {
            guard let url = page.flatMap(model.imageURL) else { return }
            thumbnail = await Task.detached { (try? PageImaging.load(url, maxEdge: 160)).map { NSImage(cgImage: $0, size: .zero) } }.value
        }
    }
}

/// Where a spread is cut into two pages: drag the line or use the slider.
struct SplitSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let pageID: PageID
    @State private var split = 0.5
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
                } else {
                    ProgressView().frame(height: 300)
                }
            }
            .frame(maxHeight: 420)
            Slider(value: $split, in: 0.1...0.9).accessibilityLabel("Split position")
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.buttonStyle(.primer).keyboardShortcut(.cancelAction)
                Button("Split") { model.adjustSplit(pageID, to: split); dismiss() }
                    .buttonStyle(.primerPrimary).keyboardShortcut(.defaultAction)
            }
        }
        .padding(18)
        .frame(width: 560)
        .task {
            guard let page = model.page(pageID), let original = page.sourceImage, let images = model.services?.images else { return }
            split = page.splitFraction ?? 0.5
            let turns = page.quarterTurns
            let data = try? await Task.detached { try PhotoImport.preview(original: original, quarterTurns: turns, library: images) }.value

            image = data.flatMap(NSImage.init(data:))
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
