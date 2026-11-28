import AppKit
import JournalCore
import SwiftUI

/// Settings: label-left, control-right rows with no descriptions, in Readers, Journal and Storage tabs.
struct SettingsView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        ScrollView {
            VStack(spacing: 24) {
                Segmented(label: "Settings", options: SettingsTab.allCases.map { ($0, $0.rawValue) }, selection: $model.settingsTab)
                    .fixedSize()
                Group {
                    switch model.load {
                    case .loading: StateView(kind: .loading("Loading…"))
                    case let .failed(message): StateView(kind: .error(message, retry: { Task { await model.reload() } }))
                    case .ready:
                        switch model.settingsTab {
                        case .readers: ReadersTab()
                        case .journal: JournalTab()
                        case .storage: StorageTab()
                        }
                    }
                }
                .frame(maxWidth: 460)
            }
            .padding(.horizontal, 24).padding(.vertical, 28)
            .frame(maxWidth: .infinity)
        }
        .background(Primer.canvasDefault)
        .sheet(item: $model.signifierSheet) { draft in SignifierSheet(draft: draft) }
    }
}

/// A bordered group of rows with dividers.
struct RowGroup<Content: View>: View {
    @ViewBuilder var content: Content
    var body: some View {
        // Rows sit 1pt apart on the border colour, which draws the dividers. Group spreads the modifiers over each row.
        VStack(spacing: 1) {
            Group { content }
                .padding(.horizontal, 14).padding(.vertical, 10)
                .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                .background(Primer.canvasDefault)
        }
        .background(Primer.borderDefault)
        .font(Primer.body)
        .foregroundStyle(Primer.fgDefault)
        .primerBox()
    }
}

struct Row<Trailing: View>: View {
    var label: String
    @ViewBuilder var trailing: Trailing
    var body: some View {
        HStack(spacing: 10) {
            Text(label).frame(maxWidth: .infinity, alignment: .leading)
            trailing
        }
    }
}

struct ReadersTab: View {
    @Environment(AppModel.self) private var model
    @AppStorage("mainReader") private var mainReader = "Claude"
    @AppStorage("secondReader") private var secondReader = "Gemma 4 31B"
    @AppStorage("readOnImport") private var readOnImport = true
    @AppStorage("useGlossary") private var useGlossary = true
    @AppStorage("examplePages") private var examplePages = 3
    @State private var keyFor: String?
    @State private var key = ""

    private let choices = ["Claude", "Codex", "Gemma 4 31B", "OpenRouter"]

    var body: some View {
        VStack(spacing: 20) {
            RowGroup {
                ForEach(model.accounts) { account in
                    Row(label: account.name) { accountControls(account) }
                }
            }
            RowGroup {
                Row(label: "Main reader") { picker($mainReader, choices) }
                Row(label: "Second reader") { picker($secondReader, choices + ["None"]) }
                Toggle("Read on import", isOn: $readOnImport).toggleStyle(PrimerSwitchStyle())
                Toggle("Use glossary", isOn: $useGlossary).toggleStyle(PrimerSwitchStyle())
                Row(label: "Example pages") {
                    Stepper(value: $examplePages, in: 0...10) { Text("\(examplePages)").monospacedDigit() }.fixedSize()
                }
            }
        }
        .sheet(item: Binding(get: { keyFor.map { KeyTarget(name: $0) } }, set: { keyFor = $0?.name })) { target in
            VStack(alignment: .leading, spacing: 14) {
                Text("\(target.name) API Key").font(Primer.bodyStrong).frame(maxWidth: .infinity)
                SecureField("Key", text: $key).primerField().accessibilityLabel("API key")
                HStack {
                    Spacer()
                    Button("Cancel") { keyFor = nil; key = "" }.buttonStyle(.primer).keyboardShortcut(.cancelAction)
                    // ponytail: the Keychain write belongs to Readers/; this only flips the row's status.
                    Button("Save") { setStatus(target.name, .signedIn); keyFor = nil; key = "" }
                        .buttonStyle(.primerPrimary).keyboardShortcut(.defaultAction).disabled(key.isEmpty)
                }
            }
            .padding(18)
            .frame(width: 360)
        }
    }

    @ViewBuilder private func accountControls(_ a: ReaderAccount) -> some View {
        if a.status != .noKey {
            StatusDot(color: color(a.status))
            Text(a.status.rawValue).font(Primer.small).foregroundStyle(Primer.fgMuted)
        }
        switch (a.auth, a.status) {
        case (.subscriptionOrKey, .notSignedIn), (.subscriptionOrKey, .offline):
            Menu("Sign In…") {
                Button("Subscription") { setStatus(a.name, .waiting) }
                Button("API Key…") { keyFor = a.name }
            }
            .fixedSize()
        case (.key, .noKey), (.key, .offline):
            Button("Add Key…") { keyFor = a.name }.buttonStyle(.primer)
        default:
            EmptyView()
        }
    }

    private func picker(_ value: Binding<String>, _ options: [String]) -> some View {
        Picker("", selection: value) { ForEach(options, id: \.self) { Text($0).tag($0) } }
            .labelsHidden().fixedSize()
    }

    private func color(_ s: ReaderAccount.Status) -> Color {
        switch s {
        case .signedIn, .running: Primer.successFg
        case .waiting: Primer.attentionDot
        case .offline: Primer.dangerFg
        case .notSignedIn, .noKey: Primer.borderDefault
        }
    }

    private func setStatus(_ name: String, _ status: ReaderAccount.Status) {
        if let i = model.accounts.firstIndex(where: { $0.name == name }) { model.accounts[i].status = status }
    }

    private struct KeyTarget: Identifiable { var name: String; var id: String { name } }
}

struct JournalTab: View {
    @Environment(AppModel.self) private var model
    @AppStorage("notebook") private var notebook = "Notebook 1"
    @State private var notice: String?

    var body: some View {
        VStack(spacing: 20) {
            let unknown = model.unknownMarks
            if let first = unknown.first {
                HStack(spacing: 12) {
                    Crop(page: first.page, line: first.line).frame(width: 96, height: 34)
                    VStack(alignment: .leading, spacing: 0) {
                        Text("Unknown mark").font(Primer.bodyStrong)
                        Text("\(unknown.count) \(unknown.count == 1 ? "line" : "lines") · page \(first.page.order)").font(Primer.small).foregroundStyle(Primer.attentionText)
                    }
                    Spacer()
                    Button("Name It…") { model.newSignifierFromUnknown() }.buttonStyle(.primer)
                }
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.attentionSubtle))
                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.attentionEmphasis))
            }

            RowGroup {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Signifiers")
                    FlowLayout(spacing: 6, lineSpacing: 6) {
                        ForEach(model.profile.signifiers) { s in
                            Button {
                                model.signifierSheet = SignifierDraft(symbol: s.symbol, name: s.name, meaning: s.meaning, original: s)
                            } label: {
                                HStack(spacing: 6) {
                                    Text(s.symbol).font(Primer.mono).foregroundStyle(Primer.fgMuted)
                                    Text(s.name)
                                }
                                .padding(.horizontal, 10).frame(height: 28)
                                .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.canvasDefault))
                                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.borderDefault))
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Edit \(s.name)")
                        }
                        Button { model.signifierSheet = SignifierDraft(symbol: "", name: "", meaning: .note) } label: {
                            Text("+").foregroundStyle(Primer.fgMuted).frame(width: 28, height: 28)
                                .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.borderDefault, style: StrokeStyle(lineWidth: 1, dash: [3, 2])))
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Add signifier")
                    }
                }
                Row(label: "Dates") {
                    Picker("", selection: Binding(get: { model.profile.dateFormat }, set: { model.setDateFormat($0) })) {
                        ForEach(DateFormat.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                    }
                    .labelsHidden().fixedSize()
                }
                Row(label: "Notebook") {
                    // ponytail: notebooks are names only; JournalCore has no notebook on PageRecord yet.
                    Picker("", selection: $notebook) { ForEach(model.services?.notebooks ?? [], id: \.self) { Text($0).tag($0) } }
                        .labelsHidden().fixedSize()
                }
            }
        }
    }
}

/// A crop of the photo around a line's first word, for unknown marks.
struct Crop: View {
    @Environment(AppModel.self) private var model
    let page: PageRecord
    let line: Int
    @State private var image: NSImage?

    var body: some View {
        Group {
            if let image, let r = model.box(page: page.id, line: line) {
                GeometryReader { geo in
                    let scale = geo.size.height / max(r.height * image.size.height, 1)
                    Image(nsImage: image).resizable()
                        .frame(width: image.size.width * scale, height: image.size.height * scale)
                        .offset(x: -r.x * image.size.width * scale + 4, y: -r.y * image.size.height * scale)
                }
            } else {
                Primer.canvasDefault
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 4))
        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault))
        .accessibilityLabel("Mark from page \(page.order)")
        .task(id: page.id) { image = model.imageURL(page).flatMap(NSImage.init(contentsOf:)) }
    }
}

struct SignifierSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State var draft: SignifierDraft
    @State private var confirmDelete = false
    @FocusState private var symbolFocused: Bool

    private enum Kind: Hashable { case task, note, modifier, subItem }

    var body: some View {
        let duplicate = model.profile.signifiers.first { $0.symbol == draft.symbol.trimmingCharacters(in: .whitespaces) && $0.symbol != draft.original?.symbol }
        let invalid = draft.symbol.contains(where: \.isWhitespace) || draft.symbol == JournalProfile.unknownSymbol
        let valid = !draft.symbol.trimmingCharacters(in: .whitespaces).isEmpty && !draft.name.trimmingCharacters(in: .whitespaces).isEmpty && duplicate == nil && !invalid
        let unknown = model.unknownMarks

        VStack(alignment: .leading, spacing: 14) {
            Text(draft.original == nil ? "New Signifier" : "Edit Signifier").font(Primer.bodyStrong).frame(maxWidth: .infinity)

            HStack(spacing: 6) {
                if draft.fromUnknown {
                    ForEach(Array(unknown.prefix(3).enumerated()), id: \.offset) { _, u in Crop(page: u.page, line: u.line).frame(width: 96, height: 34) }
                }
                // ponytail: drawing a box round an example on a page is not built yet.
                Button(draft.fromUnknown ? "+" : "Choose on Page…") {}
                    .buttonStyle(.plain).font(Primer.small).foregroundStyle(Primer.fgMuted)
                    .padding(.horizontal, 10).frame(height: 36)
                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault, style: StrokeStyle(lineWidth: 1, dash: [3, 2])))
                    .disabled(true)
                    .accessibilityLabel("Choose an example on a page")
            }

            HStack(alignment: .top, spacing: 10) {
                TextField("", text: Binding(get: { draft.symbol }, set: { draft.symbol = String($0.prefix(2)) }))
                    .textFieldStyle(.plain)
                    .font(.system(size: 20, design: .monospaced))
                    .multilineTextAlignment(.center)
                    .frame(width: 52, height: 52)
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(symbolFocused ? Primer.accentFg : Primer.borderDefault, lineWidth: symbolFocused ? 2 : 1))
                    .focused($symbolFocused)
                    .accessibilityLabel("Symbol")
                VStack(alignment: .leading, spacing: 6) {
                    TextField("Name", text: $draft.name).primerField().accessibilityLabel("Name")
                    HStack(spacing: 4) {
                        ForEach(["↳", "→", "○", "•", "*", "!", "?", "✓", "<", "~"], id: \.self) { ch in
                            Button { draft.symbol = ch } label: {
                                Text(ch).font(Primer.mono).frame(width: 24, height: 20)
                                    .background(RoundedRectangle(cornerRadius: 4).fill(Primer.canvasSubtle))
                                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault))
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Use \(ch)")
                        }
                    }
                }
            }
            if let duplicate {
                Text("Already used by \(duplicate.name)").font(Primer.small).foregroundStyle(Primer.dangerFg).padding(.top, -8)
            } else if invalid {
                Text("Use a symbol without spaces").font(Primer.small).foregroundStyle(Primer.dangerFg).padding(.top, -8)
            }

            Segmented(label: "Means", options: [(Kind.task, "Task"), (.note, "Note"), (.modifier, "Modifier"), (.subItem, "Sub-item")],
                      selection: Binding(get: { kind }, set: { setKind($0) }), fill: true)
            if case let .task(state) = draft.meaning {
                HStack {
                    Text("State").font(.system(size: 13)).foregroundStyle(Primer.fgMuted)
                    Spacer()
                    Picker("", selection: Binding(get: { state }, set: { draft.meaning = .task($0) })) {
                        ForEach(TaskState.allCases, id: \.self) { Text($0.rawValue.capitalized).tag($0) }
                    }
                    .labelsHidden().fixedSize()
                }
                .padding(.top, -4)
            }
            if draft.fromUnknown {
                Toggle("Update \(unknown.count) past \(unknown.count == 1 ? "line" : "lines")", isOn: $draft.updatePast).font(.system(size: 13))
            }
            if confirmDelete, let s = draft.original {
                Text("Lines with \(s.symbol) become notes.").font(.system(size: 13))
                    .padding(.horizontal, 10).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: Primer.radius).fill(Primer.dangerSubtle))
                    .overlay(RoundedRectangle(cornerRadius: Primer.radius).strokeBorder(Primer.dangerMuted))
            }
            HStack(spacing: 8) {
                if let s = draft.original {
                    Button(confirmDelete ? "Delete" : "Delete…") {
                        if confirmDelete { model.deleteSignifier(s.symbol); dismiss() } else { confirmDelete = true }
                    }
                    .buttonStyle(.primerDanger)
                }
                Spacer()
                Button("Cancel") { dismiss() }.buttonStyle(.primer).keyboardShortcut(.cancelAction)
                Button(draft.original == nil ? "Add" : "Save") {
                    do { try model.saveSignifier(draft); dismiss() } catch { model.error = "That symbol cannot be used." }
                }
                .buttonStyle(.primerPrimary).keyboardShortcut(.defaultAction).disabled(!valid)
            }
        }
        .padding(18)
        .frame(width: 400)
        .onAppear { symbolFocused = true }
    }

    private var kind: Kind {
        switch draft.meaning {
        case .task: .task
        case .note: .note
        case .modifier: .modifier
        case .subItem: .subItem
        }
    }

    private func setKind(_ k: Kind) {
        switch k {
        case .task: if case .task = draft.meaning {} else { draft.meaning = .task(.open) }
        case .note: draft.meaning = .note
        case .modifier: draft.meaning = .modifier
        case .subItem: draft.meaning = .subItem
        }
    }
}

struct StorageTab: View {
    @Environment(AppModel.self) private var model
    @AppStorage("keepOriginals") private var keepOriginals = true
    @State private var size: String?
    @State private var backup: Bool?

    var body: some View {
        RowGroup {
            Row(label: "Library") {
                Text(size ?? "…").font(Primer.small).foregroundStyle(Primer.fgMuted)
                Button("Show") { if let url = model.services?.library { NSWorkspace.shared.activateFileViewerSelecting([url]) } }.buttonStyle(.primer)
            }
            Toggle("Keep original photos", isOn: $keepOriginals).toggleStyle(PrimerSwitchStyle())
            Row(label: "Backup") {
                if let backup {
                    StatusDot(color: backup ? Primer.successFg : Primer.attentionDot)
                    Text(backup ? "Time Machine on" : "Time Machine off").font(Primer.small).foregroundStyle(Primer.fgMuted)
                    if !backup {
                        Button("Set Up") {
                            NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.Time-Machine-Settings.extension")!)
                        }
                        .buttonStyle(.primer)
                    }
                } else {
                    ProgressView().controlSize(.small)
                }
            }
            Row(label: "Export") {
                Menu("Export") {
                    Button("Markdown…") { Exporter.markdown(model.days, profile: model.profile, name: "Journal") }
                    Button("PDF…") { Exporter.pdf(model.days, profile: model.profile, name: "Journal") }
                    Button("Archive…") { archive() }
                }
                .fixedSize()
                .disabled(model.days.isEmpty)
            }
        }
        .task {
            if let url = model.services?.library { size = await Self.folderSize(url) }
            backup = await Self.timeMachineConfigured()
        }
    }

    private static func folderSize(_ url: URL) async -> String {
        let bytes = await Task.detached {
            let files = FileManager.default.enumerator(at: url, includingPropertiesForKeys: [.fileSizeKey])?.allObjects as? [URL] ?? []
            return files.reduce(0) { $0 + ((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }
        }.value
        return ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
    }

    /// `tmutil destinationinfo` lists configured backup disks.
    private static func timeMachineConfigured() async -> Bool {
        await Task.detached {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/tmutil")
            p.arguments = ["destinationinfo"]
            let pipe = Pipe()
            p.standardOutput = pipe
            p.standardError = Pipe()
            guard (try? p.run()) != nil else { return false }
            let out = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            p.waitUntilExit()
            return out.contains("ID")
        }.value
    }

    private func archive() {
        guard let library = model.services?.library else { return }
        Exporter.save(name: "Journal", ext: "zip") { url in
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
            p.arguments = ["-c", "-k", "--keepParent", library.path, url.path]
            try p.run()
            p.waitUntilExit()
        }
    }
}
