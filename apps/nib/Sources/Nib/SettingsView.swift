import AppKit
import NibCore
import SwiftUI

/// Settings: label-left, control-right rows in Readers, Journal and Storage tabs.
/// The main window shows the model's signifier sheet (Name It from Review lands there); the Settings
/// window keeps its own, so one sheet never opens in both.
struct SettingsView: View {
    @Environment(AppModel.self) private var model
    var inSettingsWindow = false
    @State private var windowSheet: SignifierDraft?

    var body: some View {
        @Bindable var model = model
        let sheet = inSettingsWindow ? $windowSheet : $model.signifierSheet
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
                        case .journal: JournalTab(sheet: sheet)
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
        .sheet(item: sheet) { draft in SignifierSheet(draft: draft) }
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

/// A preview of the next read, including the account state and model choices that can change its destination.
struct ReaderDestinations: View {
    @Environment(AppModel.self) private var model
    @AppStorage(ReaderSettings.main) private var main = Provider.claude
    @AppStorage(ReaderSettings.second) private var second = ReaderSettings.none
    @AppStorage(ReaderSettings.allowFallback) private var allowFallback = false
    @AppStorage(ReaderSettings.claudeMode) private var claudeMode = "subscription"
    @AppStorage(ReaderSettings.openRouterModel(.main)) private var mainRouter = ""
    @AppStorage(ReaderSettings.openRouterModel(.second)) private var secondRouter = ""
    @AppStorage(AppModel.prepareWithAIKey) private var prepareWithAI = true
    var inSettings = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if model.services?.usesLiveAccounts == false {
                Text("Demo pages stay on this Mac.")
            } else {
                Text(summary)
            }
            if inSettings || (allowFallback && hasCloudReader) {
                Text("With fallback on, Nib can send the page and examples to OpenAI, Anthropic or OpenRouter if a cloud reader is unavailable. Ollama never switches to a cloud reader.")
            }
        }
        .font(Primer.small).foregroundStyle(Primer.fgMuted)
        .fixedSize(horizontal: false, vertical: true)
    }

    private var hasCloudReader: Bool {
        main != .ollama || Provider(rawValue: second).map { $0 != .ollama } == true
    }

    private var summary: String {
        let second = Provider(rawValue: second)
        guard let pick = ReaderSettings.pick(main: main, second: second, allowFallback: allowFallback,
                                             openRouterConfigured: !mainRouter.isEmpty || !secondRouter.isEmpty, available: model.isAvailable)
        else { return "Reading will wait for \(name(main)). Check its account and model in Settings › Readers." }
        let readers = [pick.main, pick.second].compactMap { $0 }
        let names = readers.map(name).joined(separator: " and ")
        let unknown = readers.contains { model.accounts[model.account($0)] == nil }
        var text = unknown ? "Nib will try \(names) for the page and any examples. Availability is unknown."
                           : "When reading, Nib sends the page and any examples to \(names)."
        if let second, !readers.contains(second) { text += " \(name(second)) is unavailable." }
        // With Read on import off too: preparing happens on import, and again on request.
        if prepareWithAI { text += " \(name(pick.main)) also gets each page it prepares: on import, and when you prepare again or adjust a split." }
        return text
    }

    private func name(_ provider: Provider) -> String {
        switch provider {
        case .claude: claudeMode == "apiKey" ? "Claude API (Anthropic)" : "Claude (Anthropic)"
        case .codex: "Codex (OpenAI)"
        case .ollama: "Ollama on this Mac"
        case .openRouter: "OpenRouter"
        }
    }
}

struct ReadersTab: View {
    @Environment(AppModel.self) private var model
    @AppStorage(ReaderSettings.main) private var mainReader = Provider.claude.rawValue
    @AppStorage(ReaderSettings.second) private var secondReader = ReaderSettings.none
    @AppStorage(ReaderSettings.claudeMode) private var claudeMode = "subscription"
    @AppStorage(ReaderSettings.claudeModel) private var claudeModel = AnthropicAPIReader.defaultModel
    @AppStorage(ReaderSettings.claudeFallback) private var claudeFallback = false
    @AppStorage(ReaderSettings.allowFallback) private var allowFallback = false
    @AppStorage("readOnImport") private var readOnImport = true
    @AppStorage("useGlossary") private var useGlossary = true
    @AppStorage("examplePages") private var examplePages = 3
    @AppStorage(ReaderSettings.learnFromFixes) private var learnFromFixes = true
    @AppStorage(ReaderSettings.boxModel) private var boxModel = WordLocator.defaultModel
    @State private var keyFor: Account?
    @State private var key = ""

    var body: some View {
        VStack(spacing: 20) {
            RowGroup {
                Row(label: "Claude") {
                    let apiKey = claudeMode == "apiKey"
                    let s = model.accounts[apiKey ? .claudeKey : .claudeSubscription]
                    status(s)
                    if s?.isReady == true {
                        // ponytail: no Sign Out for the subscription; the CLI keeps its own sign-in (AGENTS.md).
                        Menu(apiKey ? "API Key" : "Subscription") {
                            if apiKey {
                                Button("Replace…") { keyFor = .claudeKey }
                                Button("Use Subscription") { model.signInClaude() }
                                Button("Sign Out", role: .destructive) { model.removeKey(for: .claudeKey) }
                            } else {
                                Button("Use API Key…") { keyFor = .claudeKey }
                            }
                        }
                        .fixedSize()
                    } else if s != nil, s != .waitingForBrowser {
                        Menu("Sign In…") {
                            Button("Subscription") { model.signInClaude() }
                            Button("API Key…") { keyFor = .claudeKey }
                        }
                        .fixedSize()
                    }
                }
                Row(label: "Codex") { status(model.accounts[.codex]) }
                Row(label: "Ollama") { status(model.accounts[.ollama]) }
                Row(label: "OpenRouter") {
                    status(model.accounts[.openRouter])
                    if model.accounts[.openRouter]?.isReady == true {
                        Menu("Key") {
                            Button("Replace…") { keyFor = .openRouter }
                            Button("Remove", role: .destructive) { model.removeKey(for: .openRouter) }
                        }
                        .fixedSize()
                    } else {
                        Button("Add Key…") { keyFor = .openRouter }.buttonStyle(.primer)
                    }
                }
            }
            RowGroup {
                Row(label: "Main reader") { picker($mainReader, none: false) }
                modelRow(.main, provider: mainReader)
                Row(label: "Second reader") { picker($secondReader, none: true) }
                modelRow(.second, provider: secondReader)
                VStack(alignment: .leading, spacing: 6) {
                    Toggle("Allow fallback to other readers", isOn: $allowFallback).toggleStyle(PrimerSwitchStyle())
                    ReaderDestinations(inSettings: true)
                }
                OllamaModelRow(label: "Word boxes", key: ReaderSettings.boxModel, default: WordLocator.defaultModel, models: model.ollamaModels,
                               running: model.accounts[.ollama]?.isReady == true, off: true)
                    .onChange(of: boxModel) { model.boxSettingChanged() }
                if claudeMode == "apiKey", [mainReader, secondReader].contains(Provider.claude.rawValue) {
                    Row(label: "Claude model") {
                        TextField("", text: $claudeModel).primerField().frame(width: 200).accessibilityLabel("Claude model")
                    }
                    Toggle("Allow Anthropic to try another Claude model", isOn: $claudeFallback).toggleStyle(PrimerSwitchStyle())
                }
                Toggle("Read on import", isOn: $readOnImport).toggleStyle(PrimerSwitchStyle())
                Toggle("Use glossary", isOn: $useGlossary).toggleStyle(PrimerSwitchStyle())
                Toggle("Learn from my fixes", isOn: $learnFromFixes).toggleStyle(PrimerSwitchStyle())
                Row(label: "Example pages") {
                    Stepper(value: $examplePages, in: 0...10) { Text("\(examplePages)").monospacedDigit() }.fixedSize()
                }
                if let fixes = model.fixesPerPage {
                    Row(label: "Words fixed per page") {
                        Text(fixes.before.map { "\(Self.one(fixes.now)) (was \(Self.one($0)))" } ?? Self.one(fixes.now))
                            .monospacedDigit().foregroundStyle(Primer.fgMuted)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .disabled(model.services?.usesLiveAccounts != true)
        .task { await model.refreshAccounts() }
        .sheet(item: $keyFor) { account in
            VStack(alignment: .leading, spacing: 14) {
                Text(account == .openRouter ? "OpenRouter API Key" : "Claude API Key").font(Primer.bodyStrong).frame(maxWidth: .infinity)
                SecureField("Key", text: $key).primerField().accessibilityLabel("API key")
                HStack {
                    Spacer()
                    Button("Cancel") { keyFor = nil; key = "" }.buttonStyle(.primer).keyboardShortcut(.cancelAction)
                    Button("Save") { model.saveKey(key, for: account); keyFor = nil; key = "" }
                        .buttonStyle(.primerPrimary).keyboardShortcut(.defaultAction)
                        .disabled(key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding(18)
            .frame(width: 360)
        }
    }

    /// "3.1"
    private static func one(_ x: Double) -> String { x.formatted(.number.precision(.fractionLength(1))) }

    /// Ollama picks an installed model; OpenRouter takes a model ID; the Claude subscription a model and thinking effort.
    @ViewBuilder private func modelRow(_ role: ReaderRole, provider: String) -> some View {
        switch Provider(rawValue: provider) {
        case .claude where claudeMode != "apiKey" && (role == .main || mainReader != Provider.claude.rawValue): ClaudeRows()
        case .ollama: OllamaModelRow(key: ReaderSettings.ollamaModel(role), default: ReaderSettings.defaultOllamaModel, models: model.ollamaModels,
                                     running: model.accounts[.ollama]?.isReady == true)
        case .openRouter: OpenRouterModelRow(key: ReaderSettings.openRouterModel(role))
        default: EmptyView()
        }
    }

    @ViewBuilder private func status(_ s: ReaderStatus?) -> some View {
        if let s {
            if s != .noKey { StatusDot(color: color(s)) }
            Text(text(s)).font(Primer.small).foregroundStyle(Primer.fgMuted).help(detail(s))
        } else {
            ProgressView().controlSize(.small)
        }
    }

    private func picker(_ value: Binding<String>, none: Bool) -> some View {
        Picker("", selection: value) {
            ForEach(Provider.allCases, id: \.rawValue) { Text($0.title).tag($0.rawValue) }
            if none { Text("Off").tag(ReaderSettings.none) }
        }
        .labelsHidden().fixedSize()
    }

    private func text(_ s: ReaderStatus) -> String {
        switch s {
        case .signedIn: "Signed in"
        case .notSignedIn: "Not signed in"
        case .waitingForBrowser: "Waiting for browser"
        case .running: "Running"
        case .noKey: "No key"
        case .notInstalled: "Not installed"
        case .offline: "Offline"
        }
    }

    private func detail(_ s: ReaderStatus) -> String {
        switch s {
        case let .running(version): "Version \(version)"
        case let .offline(reason): reason
        default: ""
        }
    }

    private func color(_ s: ReaderStatus) -> Color {
        switch s {
        case .signedIn, .running: Primer.successFg
        case .waitingForBrowser: Primer.attentionDot
        case .offline: Primer.dangerFg
        case .notSignedIn, .noKey, .notInstalled: Primer.borderDefault
        }
    }
}

extension Account: Identifiable { var id: Self { self } }

/// An installed Ollama model, with Off when `off`; says how to install a chosen model Ollama does not have.
private struct OllamaModelRow: View {
    @AppStorage private var model: String
    let label: String
    let models: [(name: String, size: Int64)]
    /// Ollama answered, so a model missing from `models` is not installed.
    let running: Bool
    let off: Bool

    init(label: String = "Model", key: String, default value: String, models: [(name: String, size: Int64)], running: Bool, off: Bool = false) {
        _model = AppStorage(wrappedValue: value, key)
        self.label = label
        self.models = models
        self.running = running
        self.off = off
    }

    var body: some View {
        let names = models.map(\.name), chosen = !(off && model == ReaderSettings.none)
        Row(label: label) {
            Picker("", selection: $model) {
                ForEach(names.contains(model) || !chosen ? names : [model] + names, id: \.self) { Text($0).tag($0) }
                if off { Text("Off").tag(ReaderSettings.none) }
            }
            .labelsHidden().fixedSize()
            .accessibilityLabel(label)
        }
        if chosen, running, !names.contains(model) {
            Text("Not installed — ollama pull \(model)")
                .font(Primer.small).foregroundStyle(Primer.attentionFg).textSelection(.enabled)
        }
        // Loading a model bigger than half the Mac's memory leaves too little for everything else.
        if let size = models.first(where: { $0.name == model })?.size, size > ProcessInfo.processInfo.physicalMemory / 2 {
            Text("Needs about \(Int((Double(size) / 1e9).rounded())) GB; may slow this Mac.")
                .font(Primer.small).foregroundStyle(Primer.attentionFg)
        }
    }
}

/// The Claude subscription's model and thinking, Nib's own rather than Claude Code's.
private struct ClaudeRows: View {
    @AppStorage(ReaderSettings.claudeCLIModel) private var model = ClaudeCLIReader.defaultModel
    @AppStorage(ReaderSettings.claudeEffort) private var effort = ClaudeCLIReader.defaultEffort

    var body: some View {
        Row(label: "Model") {
            Picker("", selection: $model) { ForEach(ReaderSettings.claudeModels, id: \.self) { Text($0.capitalized).tag($0) } }
                .labelsHidden().fixedSize().accessibilityLabel("Claude model")
        }
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Thinking")
                Text("Higher thinking reads more carefully and more slowly: about 25 s a page at Medium, 1½–3 min at Extra high.")
                    .font(Primer.small).foregroundStyle(Primer.fgMuted).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Picker("", selection: $effort) { ForEach(ClaudeCLIReader.efforts, id: \.self) { Text(ReaderSettings.effortTitle($0)).tag($0) } }
                .labelsHidden().fixedSize().accessibilityLabel("Claude thinking")
        }
    }
}

private struct OpenRouterModelRow: View {
    @AppStorage private var model: String

    init(key: String) { _model = AppStorage(wrappedValue: "", key) }

    var body: some View {
        Row(label: "Model") {
            TextField("vendor/model", text: $model).primerField().frame(width: 200).accessibilityLabel("OpenRouter model")
        }
    }
}

struct JournalTab: View {
    @Environment(AppModel.self) private var model
    @Binding var sheet: SignifierDraft?

    var body: some View {
        VStack(spacing: 20) {
            let unknown = model.unknownMarks
            if let first = unknown.first {
                HStack(spacing: 12) {
                    Crop(page: first.page, line: first.line).frame(width: 96, height: 34)
                    VStack(alignment: .leading, spacing: 0) {
                        Text("Unknown mark").font(Primer.bodyStrong)
                        Text("\(model.unknownMarkCount) \(model.unknownMarkCount == 1 ? "line" : "lines") · page \(model.pageNumber(first.page))").font(Primer.small).foregroundStyle(Primer.attentionText)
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
                                sheet = SignifierDraft(symbol: s.symbol, name: s.name, meaning: s.meaning, original: s)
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
                        Button { sheet = SignifierDraft(symbol: "", name: "", meaning: .note) } label: {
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
            }
        }
    }
}

/// The photo around a line's start mark, for unknown marks.
struct Crop: View {
    @Environment(AppModel.self) private var model
    let page: PageRecord
    let line: Int
    @State private var image: NSImage?
    @State private var rect: NormalizedRect?

    var body: some View {
        Group {
            if let image, let r = rect {
                GeometryReader { geo in
                    let scale = geo.size.height / max(r.height * image.size.height, 1)
                    Image(nsImage: image).resizable()
                        .frame(width: image.size.width * scale, height: image.size.height * scale)
                        .offset(x: -r.x * image.size.width * scale, y: -r.y * image.size.height * scale)
                }
            } else {
                Primer.canvasDefault
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 4))
        // The scaled photo is far larger than the crop, and clipping only hides it: without these it took the clicks
        // (and VoiceOver hits) meant for the buttons around it, such as the signifier sheet's Add and Name It.
        .allowsHitTesting(false)
        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Primer.borderDefault))
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel("Mark from page \(model.pageNumber(page))")
        .task(id: page.id) {
            // A small decode off the main actor: the crop shows a mark about 34pt high.
            let url = model.imageURL(page)
            image = await Task.detached { url.flatMap { try? PageImaging.load($0, maxEdge: 1200) }.map { NSImage(cgImage: $0, size: .zero) } }.value
        }
        // Again when the page's boxes arrive: a waiting page gets its mark box from the pipeline.
        .task(id: model.boxCache[page.id]) { rect = await model.markRect(page: page.id, line: line) }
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

            // ponytail: "Choose on Page…" (drawing a box round an example) is not built, so it is not shown.
            if draft.fromUnknown {
                HStack(spacing: 6) {
                    ForEach(Array(unknown.prefix(3).enumerated()), id: \.offset) { _, u in Crop(page: u.page, line: u.line).frame(width: 96, height: 34) }
                }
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
                Toggle("Update \(model.unknownMarkCount) past \(model.unknownMarkCount == 1 ? "line" : "lines")", isOn: $draft.updatePast).font(.system(size: 13))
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
                Button("Show in Finder") {
                    if let folder = model.services?.location.folder { NSWorkspace.shared.activateFileViewerSelecting([folder]) }
                }
                .buttonStyle(.primer)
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
                    Button("Markdown…") { Exporter.markdownFiles(model.days) }.disabled(model.days.isEmpty)
                    Button("PDF…") { Exporter.pdf(model.days, profile: model.profile, name: "Journal") }.disabled(model.days.isEmpty)
                    Button("Archive…") { archive() }.disabled(!(model.services?.store is SQLiteStore))
                }
                .fixedSize()
            }
        }
        .task {
            if let location = model.services?.location {
                let bytes = await Task.detached { (try? location.sizeOnDisk()) ?? 0 }.value
                size = ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
            }
            backup = await Self.timeMachineConfigured()
        }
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

    /// A consistent copy of the library (database snapshot, photos, crops) in a new folder.
    private func archive() {
        guard let store = model.services?.store as? SQLiteStore, let location = model.services?.location else { return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "Journal Archive"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task {
            do {
                // The panel already asked before replacing; the old copy goes to the Trash.
                if FileManager.default.fileExists(atPath: url.path) { try FileManager.default.trashItem(at: url, resultingItemURL: nil) }
                try await store.archive(library: location, to: url)
                NSWorkspace.shared.activateFileViewerSelecting([url])
            } catch {
                model.error = AppModel.message(error)
            }
        }
    }
}
