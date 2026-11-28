import AppKit
import JournalCore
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
                if let first = offline.first, case let .offline(name) = first.status {
                    Flash(tone: .attention, icon: "exclamationmark.triangle", text: "\(name) is offline. \(offline.count) \(offline.count == 1 ? "page waits" : "pages wait") for it.") {
                        Button("Retry") { model.retryOffline() }.buttonStyle(.primer)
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
        .navigationTitle("Import")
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
        HStack(spacing: 12) {
            Group {
                if let thumbnail {
                    Image(nsImage: thumbnail).resizable().aspectRatio(contentMode: .fill)
                } else {
                    Primer.canvasSubtle
                }
            }
            .frame(width: 60, height: 40)
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault))
            .accessibilityHidden(true)

            Text(title).font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault).frame(maxWidth: .infinity, alignment: .leading)
            switch item.status {
            case .reading:
                ProgressView().controlSize(.small)
                PrimerLabel(text: "Reading")
            case .waiting:
                Button("Read") { model.retry(item.id) }.buttonStyle(.primer)
            case .ready:
                Button("Review") {
                    model.section = .review
                    model.select(page: item.pageID)
                }
                .buttonStyle(.plain).foregroundStyle(Primer.accentFg).font(.system(size: 14, weight: .medium))
            case .offline:
                PrimerLabel(text: "Offline", tone: .attention)
            case let .failed(message):
                PrimerLabel(text: "Error", tone: .danger).help(message)
                Button("Retry") { model.retry(item.id) }.buttonStyle(.primer)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .accessibilityElement(children: .combine)
        .task(id: item.file) { thumbnail = NSImage(contentsOf: item.file) }
    }

    private var title: String {
        item.pageID.flatMap { model.page($0) }.map { "Page \($0.order)" } ?? item.name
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
