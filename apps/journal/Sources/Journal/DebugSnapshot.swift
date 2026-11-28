#if DEBUG
import AppKit
import JournalCore
import SwiftUI

/// `swift run Journal -JournalSnapshot <dir>`: walks the screens and writes the app's own window
/// (plus any popover or sheet) to PNGs, then quits. Debug builds only; it draws its own views,
/// so it needs no screen-recording permission.
@MainActor
enum DebugSnapshot {
    static func runIfRequested(_ model: AppModel) async {
        guard let dir = UserDefaults.standard.string(forKey: "JournalSnapshot") else { return }
        let prefix = UserDefaults.standard.string(forKey: "JournalDemo").map { "\($0)-" } ?? ""
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        mainWindow?.setFrame(NSRect(x: 80, y: 80, width: 1280, height: 820), display: true)
        func shot(_ name: String, wait: Double = 1.2, _ step: () -> Void = {}) async {
            step()
            try? await Task.sleep(for: .seconds(wait))
            snap(prefix + name, dir)
            renderDetail(model, prefix + name, dir)
        }

        if !prefix.isEmpty, prefix != "import-" {
            await shot("loading", wait: 0.3)
            try? await Task.sleep(for: .seconds(5))
            for section in [Section.review, .days, .tasks, .glossary, .importer, .settings] {
                await shot(section.title.lowercased().replacingOccurrences(of: " ", with: "-")) { model.section = section }
            }
            NSApp.terminate(nil)
            return
        }

        try? await Task.sleep(for: .seconds(2))
        await shot("review")
        if let d = model.session?.open.first { await shot("review-wordbox") { model.pick(d) } }
        await shot("review-after-accept") { model.acceptDraft() }
        if let d = model.session?.open.first(where: { $0.secondLabel == "Glossary" }) {
            await shot("review-glossary-box") { model.pick(d) }
            model.session?.selected = nil
        }
        await shot("review-comment") {
            model.session?.focusedLine = 2
            model.startComment()
            model.session?.commentDraft = "Ask about the cold frame."
        }
        model.saveComment()
        await shot("review-comment-saved")
        await shot("review-accept-all") { model.acceptAll() }
        await shot("review-done", wait: 2) { model.done() }
        await shot("days") { model.section = .days }
        await shot("tasks") { model.section = .tasks }
        await shot("glossary-suggestion") {
            model.section = .glossary
            model.selectedGlossary = model.suggestions.first.map { "suggestion:\($0.term)" }
        }
        await shot("glossary-entry") { model.selectedGlossary = model.glossary.first.map { "entry:\($0.id)" } }
        await shot("import", wait: 2) { model.section = .importer }
        await shot("settings-readers") { model.section = .settings; model.settingsTab = .readers }
        await shot("settings-journal") { model.settingsTab = .journal }
        await shot("settings-sheet") { model.newSignifierFromUnknown() }
        model.signifierSheet = nil
        await shot("settings-storage", wait: 2) { model.settingsTab = .storage }
        NSApp.appearance = NSAppearance(named: .darkAqua)
        await shot("dark-review") {
            model.section = .review
            if let first = model.reviewPages.first { model.select(page: first.id) }
        }
        if let d = model.session?.open.first { await shot("dark-review-wordbox") { model.pick(d) } }
        await shot("dark-glossary") { model.section = .glossary }
        NSApp.terminate(nil)
    }

    /// The detail column drawn by SwiftUI itself; text fields show as placeholders here.
    private static func renderDetail(_ model: AppModel, _ name: String, _ dir: String) {
        guard model.section == .review, let session = model.session else { return }
        let photo = session.imageURL.flatMap(NSImage.init(contentsOf:))
        let content = HStack(alignment: .top, spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(0..<session.parsed.lines.count, id: \.self) { TranscriptLine(session: session, index: $0) }
            }
            .padding(20).frame(width: 520, alignment: .topLeading)
            VStack(spacing: 12) {
                if let photo, let box = session.selectedDoubt?.box { Zoom(image: photo, box: box) }
                if let photo {
                    Image(nsImage: photo).resizable().aspectRatio(contentMode: .fit)
                        .overlay { GeometryReader { geo in
                            ForEach(session.open) { d in
                                if let r = d.box {
                                    RoundedRectangle(cornerRadius: 3).strokeBorder(session.selected == d.id ? Primer.accentFg : Primer.attentionEmphasis, lineWidth: 2)
                                        .frame(width: r.width * geo.size.width, height: r.height * geo.size.height)
                                        .position(x: (r.x + r.width / 2) * geo.size.width, y: (r.y + r.height / 2) * geo.size.height)
                                }
                            }
                        } }
                }
            }
            .padding(16).frame(width: 300)
        }
        .background(Primer.canvasDefault)
        .environment(model)
        let renderer = ImageRenderer(content: content)
        renderer.scale = 2
        guard let image = renderer.nsImage, let tiff = image.tiffRepresentation,
              let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else { return }
        try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("\(name)-detail.png"))
    }

    private static var mainWindow: NSWindow? {
        NSApp.windows.first { $0.isVisible && $0.styleMask.contains(.titled) && $0.sheetParent == nil }
    }

    private static func snap(_ name: String, _ dir: String) {
        let windows = [mainWindow, mainWindow?.attachedSheet].compactMap { $0 }
            + NSApp.windows.filter { $0.isVisible && String(describing: type(of: $0)).contains("Popover") }
        for (i, window) in windows.enumerated() {
            guard let view = window.contentView?.superview ?? window.contentView, let layer = view.layer else { continue }
            let scale = window.backingScaleFactor
            let w = Int(view.bounds.width * scale), h = Int(view.bounds.height * scale)
            guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            else { continue }
            ctx.scaleBy(x: scale, y: scale)
            layer.render(in: ctx)
            guard let image = ctx.makeImage() else { continue }
            let file = URL(fileURLWithPath: dir).appendingPathComponent(i == 0 ? "\(name).png" : "\(name)-\(i).png")
            try? NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: file)
        }
    }
}
#endif
