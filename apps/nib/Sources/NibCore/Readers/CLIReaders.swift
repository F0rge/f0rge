import Foundation
import os

/// Codex CLI with the user's existing ChatGPT login (`codex login`). The app never sees the token.
public struct CodexCLIReader: Reader {
    /// nil uses Codex's default model.
    public var model: String?
    public var runner: CLIRunner
    public var timeout: Duration

    public init(model: String? = nil, runner: CLIRunner = CLIRunner(), timeout: Duration = .seconds(600)) {
        self.model = model
        self.runner = runner
        self.timeout = timeout
    }

    public var name: String { model.map { "Codex (\($0))" } ?? "Codex" }

    /// Tools and integrations a transcription never needs; turned off so the agent can only look at the attached images
    /// and answer. Each name is checked against `codex features list` (0.157.1): an unknown name makes codex fail.
    static let disabledFeatures = ["shell_tool", "unified_exec", "apps", "browser_use", "computer_use",
                                   "image_generation", "multi_agent", "memories", "plugins", "hooks",
                                   "view_image", "tool_suggest", "skill_mcp_dependency_install", "workspace_dependencies",
                                   "code_mode_host"]

    /// Arguments for `codex exec`. The prompt goes on stdin (no positional prompt), so the variadic `--image` list can come last.
    static func arguments(model: String?, directory: URL, answer: URL, images: [URL]) -> [String] {
        var args = ["exec",
                    "--sandbox", "read-only",       // any command the agent runs cannot write
                    "--ephemeral",                  // no session files
                    "--ignore-user-config",         // no user MCP servers, profiles or hooks; auth still comes from CODEX_HOME
                    "--skip-git-repo-check",        // the scratch directory is not a repo
                    "--color", "never",
                    "-c", "web_search=\"disabled\"",
                    "-C", directory.path,           // private scratch directory holding only the reader copies
                    "-o", answer.path]              // final message only, not the event log
        for f in disabledFeatures { args += ["--disable", f] }
        if let model { args += ["-m", model] }
        for image in images { args += ["--image", image.path] }
        return args
    }

    public func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        guard let exe = await runner.locate("codex") else { throw ReaderError.unavailable("Codex is not installed") }
        return try await ReaderImages.withCopies(of: image, attachments) { dir, images in
            let answer = dir.appending(path: "answer.txt")
            let args = Self.arguments(model: model, directory: dir, answer: answer, images: images)
            let result = try await runner.run(exe, args, stdin: Data(prompt.utf8), in: dir, timeout: timeout)
            guard result.status == 0 else { throw CLIRunner.failure("Codex", result) }
            guard let data = try? Data(contentsOf: answer), !data.isEmpty else { throw ReaderFailure("Codex returned no answer") }
            return String(decoding: data.prefix(runner.outputCap), as: UTF8.self)
        }
    }

    /// `codex login status`: exit 0 means signed in.
    public func status() async -> ReaderStatus {
        guard let exe = await runner.locate("codex") else { return .notInstalled }
        do {
            let r = try await CLIRunner.withScratchDirectory { try await runner.run(exe, ["login", "status"], in: $0, timeout: .seconds(20)) }
            return r.status == 0 ? .signedIn : .notSignedIn
        } catch let ReaderError.unavailable(reason) {
            return .offline(reason)
        } catch {
            return .offline(error.localizedDescription)
        }
    }
}

/// Claude Code CLI with a Claude subscription. Sign-in stays with the CLI (`claude auth login`); the app never sees the token.
public struct ClaudeCLIReader: Reader {
    /// Nib's own model and effort, so reads don't inherit Claude Code's global settings (`~/.claude/settings.json`).
    public static let defaultModel = "opus"
    // ponytail: provisional; an accuracy run against reviewed pages settles it.
    public static let defaultEffort = "medium"
    /// What `--effort` accepts (CLI 2.1.195). `--model` takes an alias (opus, sonnet, fable) or a full model id.
    public static let efforts = ["low", "medium", "high", "xhigh", "max"]

    /// nil leaves it to the CLI's own settings.
    public var model: String?
    public var effort: String?
    public var runner: CLIRunner
    public var timeout: Duration

    public init(model: String? = ClaudeCLIReader.defaultModel, effort: String? = ClaudeCLIReader.defaultEffort,
                runner: CLIRunner = CLIRunner(), timeout: Duration = .seconds(600)) {
        self.model = model
        self.effort = effort
        self.runner = runner
        self.timeout = timeout
    }

    /// "Claude" for the default model (and none), so outputs stored as "Claude" still count as this reader's.
    /// Effort is left out: changing it does not make stored pages stale.
    public var name: String { model.flatMap { $0 == Self.defaultModel ? nil : "Claude (\($0))" } ?? "Claude" }

    /// `claude -p` with no tools at all: images go in as base64 content blocks over stream-json stdin, so the model
    /// never needs the Read tool or any file access.
    static func arguments(model: String?, effort: String?, thinkingSummaries: Bool = true) -> [String] {
        var args = ["-p",
                    "--input-format", "stream-json",    // lets stdin carry image content blocks
                    "--output-format", "stream-json",   // required with stream-json input
                    "--verbose",                        // required for stream-json output with -p
                    "--tools", "",                      // no built-in tools
                    "--strict-mcp-config",              // no MCP servers (none passed)
                    "--safe-mode",                      // no hooks, plugins, CLAUDE.md or custom agents
                    "--disable-slash-commands",
                    "--no-session-persistence",
                    "--include-partial-messages"]       // stream_event deltas, for progress
        // Hidden flag: without it thinking deltas are empty. See `rejectedThinkingDisplay`.
        if thinkingSummaries { args += ["--thinking-display", "summarized"] }
        if let model { args += ["--model", model] }
        if let effort { args += ["--effort", effort] }
        return args
    }

    /// Claude binaries (by path) that refused `--thinking-display`; they are not asked again while Nib runs.
    private static let noThinkingDisplay = OSAllocatedUnfairLock(initialState: Set<String>())

    /// The CLI refused the undocumented `--thinking-display` (renamed or removed): it exits before any output, naming the flag.
    static func rejectedThinkingDisplay(_ result: CLIResult) -> Bool {
        result.status != 0 && result.stdout.isEmpty && result.stderrText.contains("--thinking-display")
    }

    /// The single stream-json user message: the images (page, then attachments), then the prompt text.
    static func input(images: [URL], prompt: String) throws -> Data {
        let blocks: [[String: Any]] = try images.map {
            ["type": "image", "source": ["type": "base64", "media_type": HTTP.mimeType($0), "data": try HTTP.base64($0)]]
        }
        let message: [String: Any] = ["type": "user", "message": ["role": "user", "content": blocks + [["type": "text", "text": prompt]]]]
        return try JSONSerialization.data(withJSONObject: message) + Data("\n".utf8)
    }

    /// The answer from the stream's final `result` event. Error text from the stream is never copied into the error.
    static func answer(from stdout: String) throws -> String {
        struct Event: Decodable { var type: String; var is_error: Bool?; var result: String?; var error: String? }
        let events = stdout.split(whereSeparator: \.isNewline).compactMap { try? JSONDecoder().decode(Event.self, from: Data($0.utf8)) }
        let signedOut = events.contains { $0.error == "authentication_failed" }
        guard let result = events.last(where: { $0.type == "result" }) else { throw ReaderFailure("Claude returned no result") }
        let text = result.result ?? ""
        if result.is_error == true {
            if signedOut || text.localizedCaseInsensitiveContains("not logged in") { throw ReaderError.unavailable("Claude is signed out") }
            throw ReaderFailure("Claude reported an error")
        }
        guard !text.isEmpty else { throw ReaderFailure("Claude returned no text") }
        return text
    }

    public func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        try await read(image: image, prompt: prompt, attachments: attachments) { _ in }
    }

    public func read(image: URL, prompt: String, attachments: [URL],
                     progress: @escaping @Sendable (ReadProgress) -> Void) async throws -> String {
        guard let exe = await runner.locate("claude") else { throw ReaderError.unavailable("Claude Code is not installed") }
        return try await ReaderImages.withCopies(of: image, attachments) { dir, images in
            let stdin = try Self.input(images: images, prompt: prompt)
            func run(summaries: Bool) async throws -> CLIResult {
                let stream = ClaudeStream(effort: effort, progress: progress)
                return try await runner.run(exe, Self.arguments(model: model, effort: effort, thinkingSummaries: summaries),
                                            stdin: stdin, in: dir, timeout: timeout, onStdoutLine: stream.take)
            }
            let summaries = !Self.noThinkingDisplay.withLock { $0.contains(exe.path) }
            var result = try await run(summaries: summaries)
            if summaries, Self.rejectedThinkingDisplay(result) {
                Self.noThinkingDisplay.withLock { _ = $0.insert(exe.path) }
                result = try await run(summaries: false)
            }
            // ponytail: the answer comes from the capped stdout. Deltas cost ~60 bytes per output token, so the 8 MiB cap
            // holds ~130k output tokens; keep the non-delta lines from `ClaudeStream` if reads ever get longer.
            do {
                return try Self.answer(from: result.stdoutText)
            } catch is ReaderFailure where result.status != 0 {
                // stderr only: stdout carries reasoning and event ids that can match a sign-in marker, and `answer(from:)`
                // already turned a signed-out result into `unavailable`.
                throw CLIRunner.failure("Claude", CLIResult(status: result.status, stdout: Data(), stderr: result.stderr))
            }
        }
    }

    /// `claude auth status --json` → `loggedIn`.
    public func status() async -> ReaderStatus {
        guard let exe = await runner.locate("claude") else { return .notInstalled }
        do {
            let r = try await CLIRunner.withScratchDirectory {
                try await runner.run(exe, ["auth", "status", "--json"], in: $0, timeout: .seconds(20))
            }
            struct Status: Decodable { var loggedIn: Bool }
            guard let s = try? JSONDecoder().decode(Status.self, from: r.stdout) else {
                return .offline("Claude status unreadable (exit \(r.status))")
            }
            return s.loggedIn ? .signedIn : .notSignedIn
        } catch let ReaderError.unavailable(reason) {
            return .offline(reason)
        } catch {
            return .offline(error.localizedDescription)
        }
    }

    /// Runs `claude auth login --claudeai`, which opens the browser; returns when the CLI exits.
    /// Show `.waitingForBrowser` while it runs, then call `status()`. Cancelling the task stops the CLI.
    public func signIn(timeout: Duration = .seconds(600)) async throws {
        guard let exe = await runner.locate("claude") else { throw ReaderError.unavailable("Claude Code is not installed") }
        let r = try await CLIRunner.withScratchDirectory {
            try await runner.run(exe, ["auth", "login", "--claudeai"], in: $0, timeout: timeout)
        }
        guard r.status == 0 else { throw CLIRunner.failure("Claude sign-in", r) }
    }
}

/// Turns `claude -p` stream-json stdout lines into `ReadProgress`. Lines come one at a time from the runner's stdout thread.
/// Only fixed fields are read; reasoning text goes to `progress` and nowhere else.
struct ClaudeStream: Sendable {
    let effort: String?
    let progress: @Sendable (ReadProgress) -> Void
    private let state = OSAllocatedUnfairLock(initialState: (model: String?.none, writing: false))

    init(effort: String?, progress: @escaping @Sendable (ReadProgress) -> Void) {
        self.effort = effort
        self.progress = progress
    }

    private struct Line: Decodable {
        struct Event: Decodable { var delta: Delta? }
        struct Delta: Decodable { var type: String; var thinking: String? }
        struct Usage: Decodable {
            var input_tokens, cache_read_input_tokens, cache_creation_input_tokens, output_tokens: Int?
        }
        var type: String
        var subtype: String?
        var model: String?
        var event: Event?
        var duration_ms, ttft_ms: Int?
        var usage: Usage?
    }

    func take(_ text: String) {
        guard let line = try? JSONDecoder().decode(Line.self, from: Data(text.utf8)) else { return }
        let update: ReadProgress? = state.withLock { s in
            switch (line.type, line.event?.delta?.type) {
            case ("system", _) where line.subtype == "init":
                s.model = line.model
                return nil
            case ("stream_event", "thinking_delta"):
                return line.event?.delta?.thinking.flatMap { $0.isEmpty ? nil : .thinking($0) }
            case ("stream_event", "text_delta") where !s.writing:
                s.writing = true
                return .writing
            case ("result", _):
                let u = line.usage
                let input = [u?.input_tokens, u?.cache_read_input_tokens, u?.cache_creation_input_tokens].compactMap { $0 }
                return .finished(ReadStats(model: s.model, effort: effort, durationMs: line.duration_ms, ttftMs: line.ttft_ms,
                                           inputTokens: input.isEmpty ? nil : input.reduce(0, +),
                                           outputTokens: u?.output_tokens))
            default:
                return nil
            }
        }
        if let update { progress(update) }
    }
}
