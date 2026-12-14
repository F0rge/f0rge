import AppKit
import NibCore
import SwiftUI

/// What `replaceReadings` does with a page's prep.
enum PrepChange: Equatable {
    /// Read Again: the same image.
    case keep
    /// Cleared; the page then goes through Prepare.
    case again
    /// These steps and outcome rendered on the crop; none of either is the page as shot.
    case use(steps: [PrepStep], outcome: PrepOutcome?)
}

/// A prep change that drops readings, or touches many pages, waiting for its confirmation on Import.
enum PrepRequest: Equatable {
    case again([PageID], earlier: Bool)
    case prepareAgain(PageID)
    case undoLastRound(PageID)
    case asShot(PageID)
}

extension PageRecord {
    /// What readers, word boxes and Review use: the prepared copy, else the crop.
    var readFile: String { prep?.file ?? imageFile }
}

/// Prepare: every page cut from a photo is prepared before it is read. The tools run first (the page outline), then,
/// with Prepare with AI, the main reader's model takes rounds (`Preparer`). One loop prepares pages one at a time, so
/// page 1 can be read while page 2 is prepared; a page goes in line for reading only once its prep is saved.
extension AppModel {
    nonisolated static let prepareWithAIKey = "prepareWithAI"

    /// Import › Prepare › Prepare with AI (on by default); off, the tools only.
    var prepareWithAI: Bool { services?.prepareWithAI() ?? true }

    /// Puts unread pages through Prepare, after any already waiting, on their rows (else in a new batch). `read`: in
    /// line for reading once prepared, else waiting for Read.
    func prepare(_ list: [PageRecord], read: Bool) {
        let new = list.filter { p in p.status == .queued && preparing?.id != p.id && !prepareQueue.contains { $0.id == p.id } }
        dropRetake(Set(new.map(\.id)))
        place(new) { _ in .preparing }
        prepareQueue += new.map { ($0.id, read) }
        guard prepareTask == nil, !prepareQueue.isEmpty else { return }
        prepareTask = Task {
            while !prepareQueue.isEmpty {
                let next = prepareQueue.removeFirst()
                preparing = (next.id, 0)
                let job = Task { await prepareOne(next.id, read: next.read) }
                prepareJob = job
                await job.value
                prepareJob = nil
                preparing = nil
            }
            prepareTask = nil
        }
    }

    /// Takes pages out of Prepare: out of line, and the current page's rounds cancelled, so it saves nothing and asks
    /// the model nothing more. Whoever cancels sees to its row.
    func cancelPrepare(_ ids: Set<PageID>) {
        prepareQueue.removeAll { ids.contains($0.id) }
        if let p = preparing, ids.contains(p.id) { prepareJob?.cancel() }
        dropRetake(ids)
    }

    /// A pending retake stops pointing at a page whose prep changes, or that is read or removed.
    func dropRetake(_ ids: Set<PageID>) {
        if let id = retakePageID, ids.contains(id) { retakePageID = nil }
    }

    /// The tools, then the AI rounds, then the page saved with its prep. No reader, or one offline, leaves the tools'
    /// steps; a crop that cannot be opened is read as shot. The model's reasons are never logged.
    private func prepareOne(_ id: PageID, read: Bool) async {
        guard let services, let page = page(id), page.status == .queued else { return }
        let images = services.images, crop = page.imageFile
        let readers = services.prepareWithAI() ? services.readers(isAvailable) : nil
        do {
            let image = try await Task.detached { try PageImaging.load(try images.url(for: crop)) }.value
            var result = (steps: await Task.detached { Preparer.automaticSteps(image) }.value, outcome: PrepOutcome?.none)
            if let readers {
                try Task.checkCancellation()
                preparing?.round = 1
                do {
                    result = try await Preparer(reader: readers.main).rounds(crop: image, steps: result.steps) { round, reply in
                        guard case .step = reply else { return }
                        Task { @MainActor in if self.preparing?.id == id { self.preparing?.round = round + 1 } }
                    }
                } catch let ReaderError.unavailable(reason) {
                    accounts[account(readers.mainProvider)] = .offline(reason)
                }
            }
            try Task.checkCancellation()
            // The store's JSON encoder refuses a non-finite value, which would fail the save.
            let steps = result.steps.filter { (try? JSONEncoder().encode($0)) != nil }, outcome = result.outcome
            let prep = try await Task.detached { try Self.prepared(crop: crop, steps: steps, outcome: outcome, images: images) }.value
            if Task.isCancelled {
                if let file = prep.file { try? images.delete(file) }
                return
            }
            log.info("Page \(page.order): prepared, \(steps.count) step(s), \(prep.rounds) round(s)\(prep.retakeReason == nil ? "" : ", held", privacy: .public)")
            await commitPrep(id, crop: crop, prep: prep, read: read)
        } catch is CancellationError {
            log.info("Page \(page.order): preparing stopped")
        } catch {
            log.info("Page \(page.order): not prepared")
            if let now = self.page(id), now.status == .queued, now.imageFile == crop { setItem(id, lineStatus(now, read: read)) }
            pump()
        }
    }

    /// Saves `prep` on an unread page and puts it back in line. Dropped, with its new file, when the page was removed,
    /// cut again or read meanwhile. The in-memory page changes as soon as the store has it, so a stale copy cannot save
    /// the old prep back; the old file goes then, unless a page still uses it.
    private func commitPrep(_ id: PageID, crop: String, prep: PagePrep, read: Bool) async {
        guard let services else { return }
        let images = services.images
        while managingLibrary { await flushWrites() }
        guard var page = page(id), page.status == .queued, page.imageFile == crop, !recutting.contains(id) else {
            if let file = prep.file { try? images.delete(file) }
            return
        }
        let old = page.prep
        page.prep = prep
        do {
            try await saveNewImage(page)
            if let file = old?.file, !fileInUse(file) { try? images.delete(file) }
        } catch {
            if let file = prep.file { try? images.delete(file) }
            self.error = Self.message(error)
        }
        if let now = self.page(id) { setItem(id, lineStatus(now, read: read)) }
        pump()
    }

    /// `steps` rendered on the crop into a new file under Images/ (never one a reader may have open), with `outcome`.
    /// No step: no copy (`file` nil), the page is read as shot.
    nonisolated static func prepared(crop: String, steps: [PrepStep], outcome: PrepOutcome?, images: ImageLibrary) throws -> PagePrep {
        guard !steps.isEmpty else { return PagePrep(file: nil, steps: [], outcome: outcome) }
        let file = "Images/\(UUID().uuidString).jpg"
        try PrepImaging.preparedJPEG(crop: try images.url(for: crop), steps).write(to: try images.url(for: file), options: .withoutOverwriting)
        return PagePrep(file: file, steps: steps, outcome: outcome)
    }

    /// Prep can change on a page not reviewed, while it is not being read, prepared or cut again.
    func canChangePrep(_ id: PageID) -> Bool {
        guard let page = page(id), page.status != .reviewed, !recutting.contains(id), !managingLibrary, retakeArriving != id else { return false }
        let status = queue.first { $0.id == id }?.status
        return status != .reading && status != .preparing
    }

    /// Prepare Earlier Pages…: pages never prepared and not reviewed. Pages with fixes or line edits are left out, so no
    /// review work is dropped in bulk.
    var earlierUnprepared: [PageID] {
        let fixed = Set(corrections.map(\.pageID))
        return pages.filter { p in
            p.status != .reviewed && p.prep == nil && !fixed.contains(p.id) && !editedPages.contains(p.id) && canChangePrep(p.id)
        }.map(\.id)
    }

    /// Prepare Again (a page, the last import, earlier pages): unread pages are prepared again, keeping Read or Not read;
    /// pages already read only when `confirmed`, losing their readings, fixes and boxes, then prepared and read afresh.
    /// The task ends once Prepare is through with them.
    @discardableResult
    func prepareAgain(_ ids: [PageID], confirmed: Bool) -> Task<Void, Never>? {
        let list = ids.compactMap(page).filter { canChangePrep($0.id) && ($0.status == .queued || confirmed) }
        guard !list.isEmpty else { return nil }
        for p in list where p.status == .queued { prepare([p], read: queue.first { $0.id == p.id }?.status != .waiting) }
        let read = list.filter { $0.status == .toReview }
        let replace = read.isEmpty ? nil : replaceReadings(read, prep: .again)
        return Task {
            await replace?.value
            await self.prepareTask?.value
        }
    }

    /// Undo Last Round: the page without the last tool its AI rounds applied; how the rounds ended stays.
    @discardableResult
    func undoLastRound(_ id: PageID, confirmed: Bool) -> Task<Void, Never>? {
        guard let prep = page(id)?.prep, let last = prep.steps.lastIndex(where: { $0.why != nil }) else { return nil }
        var steps = prep.steps
        steps.remove(at: last)
        return setPrep(id, steps: steps, outcome: prep.outcome, confirmed: confirmed)
    }

    /// Use As Shot: a prep with no copy and no verdict, so Prepare Earlier Pages leaves it alone.
    @discardableResult
    func useAsShot(_ id: PageID, confirmed: Bool) -> Task<Void, Never>? {
        guard page(id)?.prep?.file != nil else { return nil }
        return setPrep(id, steps: [], outcome: nil, confirmed: confirmed)
    }

    /// A new prep from steps already known, no model asked. An unread page changes at once; a page already read only
    /// when `confirmed`, and is then read afresh through `replaceReadings`.
    private func setPrep(_ id: PageID, steps: [PrepStep], outcome: PrepOutcome?, confirmed: Bool) -> Task<Void, Never>? {
        guard canChangePrep(id), let page = page(id), let images = services?.images else { return nil }
        if page.status == .toReview {
            return confirmed ? replaceReadings([page], prep: .use(steps: steps, outcome: outcome)) : nil
        }
        let read = queue.first { $0.id == id }?.status != .waiting, crop = page.imageFile
        dropRetake([id])
        setItem(id, .preparing)
        return Task {
            do {
                let prep = try await Task.detached { try Self.prepared(crop: crop, steps: steps, outcome: outcome, images: images) }.value
                await commitPrep(id, crop: crop, prep: prep, read: read)
            } catch {
                self.error = Self.message(error)
                if let now = self.page(id) { setItem(id, lineStatus(now, read: read)) }
            }
        }
    }

    /// Take Photo with iPhone: a photo for Import, never a retake.
    func takePhoto() {
        retakePageID = nil
        ContinuityCamera.showMenu()
    }

    /// Retake with iPhone: the Continuity Camera menu. The first photo of a delivery within `retakeWindow` replaces this
    /// held page; if none comes, nothing changes.
    func retake(_ id: PageID) {
        retakePageID = id
        ContinuityCamera.showMenu()
    }

    /// How long after Retake with iPhone a photo counts as the retake. A photo later (File › Import from iPhone after
    /// the menu was dismissed) is an ordinary import.
    // ponytail: 3 minutes covers taking the photo; Continuity Camera reports no "menu dismissed" to clear it sooner.
    static let retakeWindow: TimeInterval = 180

    /// The held page the next iPhone photo replaces, while the retake is recent.
    var pendingRetake: PageID? { Date.now.timeIntervalSince(retakeAsked) < Self.retakeWindow ? retakePageID : nil }
}

extension PagePrep {
    /// "Cropped to the page, light evened, ink darkened."; nil when no step changes the page.
    var summary: String? {
        let s = PrepSettings(steps)
        let parts = [s.quarterTurns != 0 ? "turned upright" : nil, s.corners != nil ? "cropped to the page" : nil,
                     s.evenLight > 0 ? "light evened" : nil, s.inkContrast > 0 ? "ink darkened" : nil, s.sharpen > 0 ? "sharpened" : nil]
            .compactMap { $0 }.joined(separator: ", ")
        return parts.isEmpty ? nil : parts.prefix(1).uppercased() + parts.dropFirst() + "."
    }

    /// "Prepared in 2 rounds"; "Prepared" when only the tools ran.
    var roundsText: String { rounds == 0 ? "Prepared" : rounds == 1 ? "Prepared in 1 round" : "Prepared in \(rounds) rounds" }

    /// The row's line: "Prepared in 2 rounds", or "As shot" when there is no prepared copy.
    var rowText: String { file == nil ? "As shot" : roundsText }

    var hasAIStep: Bool { steps.contains { $0.why != nil } }

    /// Why the rounds asked for a retake; nil when they did not.
    var retakeReason: String? { if case let .retake(why) = outcome { why } else { nil } }
}

extension PrepTool {
    /// As the rounds name it.
    var name: String {
        switch self {
        case .rotate: "rotate"
        case .corners: "set_corners"
        case .evenLight: "even_light"
        case .inkContrast: "ink_contrast"
        case .sharpen: "sharpen"
        }
    }
}

/// From an Import row: the prepared page or the photo as shot, how it got that way (each round behind Show steps) and
/// the ways back. A page read as shot shows that photo and Prepare Again. The model's reasons are shown here only.
struct PreparedPopover: View {
    @Environment(AppModel.self) private var model
    let page: PageRecord
    let prep: PagePrep
    @Binding var request: PrepRequest?
    var close: () -> Void
    @State private var asShot = false
    @State private var image: NSImage?
    @State private var showSteps = false
    @State private var thumbnails: [Int: NSImage] = [:]

    var body: some View {
        let prepared = prep.file != nil
        VStack(alignment: .leading, spacing: 10) {
            Text("Page \(model.pageNumber(page))").font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
            if prepared {
                Segmented(label: "Photo", options: [(value: false, title: "Prepared"), (value: true, title: "As shot")], selection: $asShot, fill: true)
            }
            Group {
                if let image { Image(nsImage: image).resizable().aspectRatio(contentMode: .fit) } else { ProgressView().controlSize(.small) }
            }
            .frame(width: 220, height: 352)
            .frame(maxWidth: .infinity)
            .accessibilityElement()
            .accessibilityAddTraits(.isImage)
            .accessibilityLabel(asShot || !prepared ? "Page as shot" : "Prepared page")
            VStack(alignment: .leading, spacing: 2) {
                Text(prep.rowText).font(Primer.bodyStrong).foregroundStyle(Primer.fgDefault)
                if prepared, let summary = prep.summary { Text(summary).font(Primer.body).foregroundStyle(Primer.fgMuted) }
            }
            .fixedSize(horizontal: false, vertical: true)
            if !prep.steps.isEmpty || prep.outcome != nil {
                DisclosureGroup("Show steps", isExpanded: $showSteps) { steps.padding(.top, 6) }
                    .font(Primer.body)
            }
            HStack(spacing: 8) {
                if prepared {
                    if prep.hasAIStep {
                        Button("Undo Last Round") { change(.undoLastRound(page.id)) { model.undoLastRound(page.id, confirmed: false) } }
                    }
                    Button("Use As Shot") { change(.asShot(page.id)) { model.useAsShot(page.id, confirmed: false) } }
                } else {
                    Button("Prepare Again") { change(.prepareAgain(page.id)) { model.prepareAgain([page.id], confirmed: false) } }
                }
            }
            .buttonStyle(.primer)
            .disabled(!model.canChangePrep(page.id))
        }
        .padding(14)
        .frame(width: 288)
        .task(id: asShot) {
            let url = asShot ? model.asShotURL(page) : model.imageURL(page)
            image = await Task.detached { url.flatMap { try? PageImaging.load($0, maxEdge: 704) }.map { NSImage(cgImage: $0, size: .zero) } }.value
        }
        .task(id: showSteps) {
            guard showSteps, prepared, thumbnails.isEmpty, let url = model.asShotURL(page) else { return }
            let steps = prep.steps
            thumbnails = await Task.detached {
                guard let crop = try? PageImaging.load(url, maxEdge: 960) else { return [:] }
                var out: [Int: NSImage] = [:]
                for (i, step) in steps.enumerated() where step.why != nil {
                    out[i] = NSImage(cgImage: PrepImaging.render(crop, steps.prefix(i + 1), maxEdge: 240), size: .zero)
                }
                return out
            }.value
        }
    }

    /// The tools first, then a row per AI round with the page after it, then how the rounds ended. Without rounds there
    /// are no thumbnails, so nothing is indented for them.
    private var steps: some View {
        let column: CGFloat? = prep.hasAIStep ? 30 : nil
        return VStack(alignment: .leading, spacing: 8) {
            if prep.steps.contains(where: { $0.why == nil }) {
                Text("Tools · page outline").font(Primer.small).foregroundStyle(Primer.fgMuted)
            }
            ForEach(Array(prep.steps.enumerated()).filter { $0.element.why != nil }, id: \.offset) { i, step in
                HStack(alignment: .top, spacing: 8) {
                    Group {
                        if let t = thumbnails[i] { Image(nsImage: t).resizable().aspectRatio(contentMode: .fit) } else { Primer.canvasSubtle }
                    }
                    .frame(width: 30, height: 42)
                    .clipShape(RoundedRectangle(cornerRadius: 3))
                    .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(Primer.borderDefault))
                    .accessibilityHidden(true)
                    row(step.tool.name, step.why ?? "")
                }
            }
            if let outcome = prep.outcome {
                let (done, why) = switch outcome { case let .done(w): (true, w); case let .retake(w): (false, w) }
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: done ? "checkmark" : "exclamationmark")
                        .foregroundStyle(done ? Primer.successFg : Primer.attentionFg).frame(width: column).accessibilityHidden(true)
                    row(done ? "done" : "retake", why)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
    }

    private func row(_ tool: String, _ why: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(tool).font(Primer.mono).foregroundStyle(Primer.fgDefault)
            if !why.isEmpty { Text(why).font(Primer.small).foregroundStyle(Primer.fgMuted) }
        }
        .accessibilityElement(children: .combine)
    }

    /// A page already read (as the model has it now) asks first on Import; an unread page changes now. The model
    /// refuses a read page without the confirmation either way.
    private func change(_ confirm: PrepRequest, _ now: () -> Task<Void, Never>?) {
        if model.page(page.id)?.status == .toReview { request = confirm } else { _ = now() }
        close()
    }
}
