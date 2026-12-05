import Foundation
import os
import Testing
@testable import NibCore

/// A temp directory holding a stub `codex` or `claude` shell script; it logs its arguments, stdin and environment there,
/// and copies each `--image` file it gets to `sent-N.jpg`. The directory is removed with the stub.
final class StubCLI {
    let dir: URL

    init(_ name: String, body: String) throws {
        dir = Synthetic.temporaryFile("bin")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let script = """
        #!/bin/sh
        log="\(dir.path)"
        printf '%s\\n' "$@" > "$log/args.txt"
        cat > "$log/stdin.txt"
        env > "$log/env.txt"
        n=0; prev=""
        for a in "$@"; do if [ "$prev" = "--image" ]; then cp "$a" "$log/sent-$n.jpg"; n=$((n+1)); fi; prev="$a"; done
        \(body)
        """
        let url = dir.appending(path: name)
        try script.write(to: url, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: url.path)
    }

    deinit { Synthetic.remove(dir) }

    var runner: CLIRunner { CLIRunner(searchDirectories: [dir]) }
    func log(_ name: String) -> String { (try? String(contentsOf: dir.appending(path: name), encoding: .utf8)) ?? "" }
    func data(_ name: String) -> Data? { try? Data(contentsOf: dir.appending(path: name)) }
}

final class CLIReaderTests {
    let image: URL
    init() throws { image = try Synthetic.writeJPEG(Synthetic.page(["Pay the rent"])) }
    deinit { Synthetic.remove(image) }

    /// Writes "answer" to the file after `-o`.
    static let codexSuccess = """
    out=""
    while [ $# -gt 0 ]; do [ "$1" = "-o" ] && out="$2"; shift; done
    printf '• Pay the rent' > "$out"
    """

    @Test func codexReadsFinalMessageWithLockedDownFlags() async throws {
        let stub = try StubCLI("codex", body: Self.codexSuccess)
        let reader = CodexCLIReader(runner: stub.runner)
        let text = try await reader.read(image: image, prompt: "Transcribe this page", attachments: [image])
        #expect(text == "• Pay the rent")

        let args = stub.log("args.txt").split(separator: "\n").map(String.init)
        #expect(args.first == "exec")
        #expect(args.contains("read-only"))
        #expect(args.contains("--ephemeral"))
        #expect(args.contains("--ignore-user-config"))
        for feature in ["shell_tool", "view_image", "tool_suggest", "skill_mcp_dependency_install", "workspace_dependencies", "code_mode_host"] {
            #expect(args.contains(feature))
        }
        #expect(args.filter { $0 == "--image" }.count == 2)
        #expect(args.last?.hasSuffix("/image-1.jpg") == true, "codex gets the reader copies, not the stored file")
        #expect(!args.contains(image.path))
        #expect(!args.contains("Transcribe this page"), "the prompt goes on stdin, not argv")
        #expect(stub.log("stdin.txt") == "Transcribe this page")
        #expect(stub.log("env.txt").contains("HOME="))
    }

    @Test func environmentKeepsOnlyWhatTheCLIsNeed() {
        let env = CLIRunner.environment(for: URL(filePath: "/opt/tools/codex"),
                                        base: ["HOME": "/Users/test", "NIB_TEST_SECRET": "should-not-leak", "OPENROUTER_API_KEY": "x"])
        #expect(env["HOME"] == "/Users/test")
        #expect(env["NIB_TEST_SECRET"] == nil && env["OPENROUTER_API_KEY"] == nil)
        #expect(env["PATH"]?.hasPrefix("/opt/tools:") == true)
    }

    @Test func readersSendMetadataFreeCopies() async throws {
        let photo = try Synthetic.writePhotoWithLocation()
        defer { Synthetic.remove(photo) }
        let original = try #require(Synthetic.inspect(Data(contentsOf: photo)))
        #expect(original.gps && original.exif && original.longEdge == 3000, "the fixture carries metadata")

        let codex = try StubCLI("codex", body: Self.codexSuccess)
        _ = try await CodexCLIReader(runner: codex.runner).read(image: photo, prompt: "p", attachments: [photo])
        for name in ["sent-0.jpg", "sent-1.jpg"] {
            let data = try #require(codex.data(name))
            let sent = try #require(Synthetic.inspect(data))
            #expect(!sent.gps && !sent.exif && !sent.tiff && sent.longEdge == 2000)
        }

        let claude = try StubCLI("claude", body: #"echo '{"type":"result","is_error":false,"result":"ok"}'"#)
        _ = try await ClaudeCLIReader(runner: claude.runner).read(image: photo, prompt: "p", attachments: [])
        let input = try JSONSerialization.jsonObject(with: Data(claude.log("stdin.txt").utf8)) as? [String: Any]
        let block = ((input?["message"] as? [String: Any])?["content"] as? [[String: Any]])?.first
        let source = try #require(block?["source"] as? [String: Any])
        #expect(source["media_type"] as? String == "image/jpeg")
        let data = try #require(Data(base64Encoded: source["data"] as? String ?? ""))
        let sent = try #require(Synthetic.inspect(data))
        #expect(!sent.gps && !sent.exif && sent.longEdge == 2000)
    }

    @Test func codexSignedOutIsOffline() async throws {
        let stub = try StubCLI("codex", body: "echo 'Error: Not logged in. Run codex login.' >&2; exit 1")
        await #expect(throws: ReaderError.unavailable("Codex is signed out")) {
            try await CodexCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: [])
        }
        #expect(await CodexCLIReader(runner: stub.runner).status() == .notSignedIn)
    }

    @Test func codexOtherFailureIsAFailedReadWithoutItsOutput() async throws {
        let stub = try StubCLI("codex", body: "echo 'model overloaded: page text here' >&2; exit 3")
        await #expect(throws: ReaderFailure("Codex exited 3")) {
            try await CodexCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: [])
        }
        let missing = try StubCLI("codex", body: "exit 127")
        await #expect(throws: ReaderError.unavailable("Codex is not installed")) {
            try await CodexCLIReader(runner: missing.runner).read(image: image, prompt: "p", attachments: [])
        }
    }

    @Test func claudeErrorResultCarriesNoModelText() {
        #expect(throws: ReaderFailure("Claude reported an error")) {
            try ClaudeCLIReader.answer(from: #"{"type":"result","is_error":true,"result":"private page words"}"#)
        }
    }

    @Test func codexStatusSignedIn() async throws {
        let stub = try StubCLI("codex", body: "echo 'Logged in using ChatGPT'")
        #expect(await CodexCLIReader(runner: stub.runner).status() == .signedIn)
        #expect(stub.log("args.txt") == "login\nstatus\n")
    }

    @Test func timeoutStopsTheWholeProcessGroup() async throws {
        // The background sleep holds stdout: signalling only the shell would leave the read waiting 30 s.
        let stub = try StubCLI("codex", body: "sleep 30 & wait")
        let start = ContinuousClock.now
        await #expect(throws: ReaderError.unavailable("codex timed out after 0.5 seconds")) {
            try await CodexCLIReader(runner: stub.runner, timeout: .milliseconds(500)).read(image: image, prompt: "p", attachments: [])
        }
        #expect(ContinuousClock.now - start < .seconds(10))
    }

    @Test func cancellingSignalsTheGrandchildren() async throws {
        let stub = try StubCLI("codex", body: #"sleep 30 & echo $! > "$log/child.txt"; wait"#)
        let runner = stub.runner, image = image
        let read = Task { try await CodexCLIReader(runner: runner, timeout: .seconds(60)).read(image: image, prompt: "p", attachments: []) }
        var child: pid_t?
        for _ in 0..<200 where child == nil {
            child = pid_t(stub.log("child.txt").trimmingCharacters(in: .whitespacesAndNewlines))
            if child == nil { try await Task.sleep(for: .milliseconds(50)) }
        }
        let grandchild = try #require(child)
        let start = ContinuousClock.now
        read.cancel()
        _ = try? await read.value
        #expect(ContinuousClock.now - start < .seconds(5))
        var alive = true
        for _ in 0..<50 where alive {
            alive = kill(grandchild, 0) == 0
            if alive { try await Task.sleep(for: .milliseconds(100)) }
        }
        #expect(!alive, "the grandchild was signalled with its group")
    }

    @Test func backgroundChildHoldingStdoutDoesNotHangTheRead() async throws {
        let stub = try StubCLI("codex", body: "sleep 30 & echo done")
        let runner = stub.runner
        let exe = try #require(await runner.locate("codex"))
        let start = ContinuousClock.now
        let result = try await CLIRunner.withScratchDirectory { try await runner.run(exe, [], in: $0, timeout: .seconds(20)) }
        #expect(result.status == 0)
        #expect(result.stdoutText == "done\n")
        #expect(ContinuousClock.now - start < .seconds(15)) // a hang waits for the 20 s timeout or the 30 s sleep; CI runners are slow
    }

    @Test func staleScratchFoldersAreRemoved() throws {
        let parent = Synthetic.temporaryFile("tmp")
        defer { Synthetic.remove(parent) }
        let fm = FileManager.default
        let stale = parent.appending(path: "nib-\(UUID().uuidString)")
        let fresh = parent.appending(path: "nib-\(UUID().uuidString)")
        let other = parent.appending(path: "nib-notes")
        for dir in [stale, fresh, other] { try fm.createDirectory(at: dir, withIntermediateDirectories: true) }
        let old = Date().addingTimeInterval(-7200)
        try fm.setAttributes([.modificationDate: old], ofItemAtPath: stale.path)
        try fm.setAttributes([.modificationDate: old], ofItemAtPath: other.path)
        CLIRunner.removeStaleScratchDirectories(in: parent)
        #expect(!fm.fileExists(atPath: stale.path))
        #expect(fm.fileExists(atPath: fresh.path))
        #expect(fm.fileExists(atPath: other.path), "only nib-<UUID> scratch folders")
    }

    @Test func notInstalled() async throws {
        let runner = CLIRunner(searchDirectories: [Synthetic.temporaryFile("empty")])
        await #expect(throws: ReaderError.unavailable("Codex is not installed")) {
            try await CodexCLIReader(runner: runner).read(image: image, prompt: "p", attachments: [])
        }
        await #expect(throws: ReaderError.unavailable("Claude Code is not installed")) {
            try await ClaudeCLIReader(runner: runner).read(image: image, prompt: "p", attachments: [])
        }
        #expect(await CodexCLIReader(runner: runner).status() == .notInstalled)
        #expect(await ClaudeCLIReader(runner: runner).status() == .notInstalled)
    }

    @Test func outputIsCapped() async throws {
        let stub = try StubCLI("codex", body: "head -c 100000 /dev/zero; exit 2")
        var runner = stub.runner
        runner.outputCap = 1000
        let exe = try #require(await runner.locate("codex"))
        let result = try await CLIRunner.withScratchDirectory { try await runner.run(exe, [], in: $0, timeout: .seconds(10)) }
        #expect(result.status == 2)
        #expect(result.stdout.count == 1000)
    }

    @Test func claudeSendsImageOverStdinWithNoTools() async throws {
        let stub = try StubCLI("claude", body: """
        echo '{"type":"system","subtype":"init","tools":[]}'
        echo '{"type":"result","subtype":"success","is_error":false,"result":"• Pay the rent"}'
        """)
        let text = try await ClaudeCLIReader(runner: stub.runner).read(image: image, prompt: "Transcribe", attachments: [])
        #expect(text == "• Pay the rent")
        let args = stub.log("args.txt").split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        #expect(args.starts(with: ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--tools", ""]))
        #expect(args.contains("--safe-mode"))
        let input = try JSONSerialization.jsonObject(with: Data(stub.log("stdin.txt").utf8)) as? [String: Any]
        let content = (input?["message"] as? [String: Any])?["content"] as? [[String: Any]] ?? []
        #expect(content.first?["type"] as? String == "image")
        #expect(content.last?["text"] as? String == "Transcribe")
    }

    @Test func claudeSignedOutIsOffline() async throws {
        let stub = try StubCLI("claude", body: """
        echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Not logged in · Please run /login"}]},"error":"authentication_failed"}'
        echo '{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}'
        """)
        await #expect(throws: ReaderError.unavailable("Claude is signed out")) {
            try await ClaudeCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: [])
        }
    }

    @Test func claudeStatusAndSignIn() async throws {
        let out = try StubCLI("claude", body: #"echo '{"loggedIn": false, "authMethod": "none"}'"#)
        #expect(await ClaudeCLIReader(runner: out.runner).status() == .notSignedIn)
        let signedIn = try StubCLI("claude", body: #"echo '{"loggedIn": true}'"#)
        #expect(await ClaudeCLIReader(runner: signedIn.runner).status() == .signedIn)
        try await ClaudeCLIReader(runner: signedIn.runner).signIn()
        #expect(signedIn.log("args.txt") == "auth\nlogin\n--claudeai\n")
    }

    @Test func claudeAsksForItsOwnModelAndEffortWithReasoningSummaries() async throws {
        let stub = try StubCLI("claude", body: #"echo '{"type":"result","is_error":false,"result":"ok"}'"#)
        func args(_ reader: ClaudeCLIReader) async throws -> [String] {
            _ = try await reader.read(image: image, prompt: "p", attachments: [])
            return stub.log("args.txt").split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        }
        func value(_ flag: String, _ args: [String]) -> String? { args.firstIndex(of: flag).map { args[$0 + 1] } }

        let standard = try await args(ClaudeCLIReader(runner: stub.runner))
        #expect(value("--model", standard) == "opus" && value("--effort", standard) == "medium")
        #expect(value("--thinking-display", standard) == "summarized" && standard.contains("--include-partial-messages"))
        #expect(ClaudeCLIReader().name == "Claude", "stored outputs named Claude stay this reader's")

        let sonnet = ClaudeCLIReader(model: "sonnet", effort: "high", runner: stub.runner)
        let chosen = try await args(sonnet)
        #expect(value("--model", chosen) == "sonnet" && value("--effort", chosen) == "high")
        #expect(sonnet.name == "Claude (sonnet)")

        let inherit = try await args(ClaudeCLIReader(model: nil, effort: nil, runner: stub.runner))
        #expect(!inherit.contains("--model") && !inherit.contains("--effort"))
    }

    @Test func claudeStreamsReasoningThenWritingThenStats() async throws {
        let stub = try StubCLI("claude", body: """
        cat <<'EOF'
        {"type":"system","subtype":"init","model":"claude-test-1"}
        {"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}}
        {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}}
        {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Two dated lines."}}}
        {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"c2ln"}}}
        {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":" One task."}}}
        {"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"• Pay"}}}
        {"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":" the rent"}}}
        {"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"end_turn"}}}
        {"type":"result","subtype":"success","is_error":false,"duration_ms":25700,"duration_api_ms":25100,"ttft_ms":1200,"usage":{"input_tokens":3,"cache_read_input_tokens":10000,"cache_creation_input_tokens":5000,"output_tokens":1900},"result":"• Pay the rent"}
        EOF
        """)
        let log = OSAllocatedUnfairLock(initialState: [ReadProgress]())
        let text = try await ClaudeCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: []) { p in
            log.withLock { $0.append(p) }
        }
        #expect(text == "• Pay the rent")
        #expect(log.withLock { $0 } == [
            .thinking("Two dated lines."), .thinking(" One task."), .writing,
            .finished(ReadStats(model: "claude-test-1", effort: "medium", durationMs: 25700, ttftMs: 1200,
                                inputTokens: 15003, outputTokens: 1900)),
        ], "empty thinking deltas and signatures send nothing; writing is sent once")
    }

    @Test func claudeRetriesOnceWithoutThinkingDisplayAndRemembers() async throws {
        let stub = try StubCLI("claude", body: """
        echo run >> "$log/calls.txt"
        for a in "$@"; do [ "$a" = "--thinking-display" ] && { echo "error: unknown option '--thinking-display'" >&2; exit 1; }; done
        echo '{"type":"result","is_error":false,"result":"ok"}'
        """)
        #expect(try await ClaudeCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: []) == "ok")
        #expect(stub.log("calls.txt") == "run\nrun\n")
        #expect(!stub.log("args.txt").contains("--thinking-display"))
        #expect(try await ClaudeCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: []) == "ok")
        #expect(stub.log("calls.txt") == "run\nrun\nrun\n", "the refusal is remembered for this binary")

        let other = try StubCLI("claude", body: #"echo run >> "$log/calls.txt"; echo 'overloaded' >&2; exit 2"#)
        await #expect(throws: ReaderFailure("Claude exited 2")) {
            try await ClaudeCLIReader(runner: other.runner).read(image: image, prompt: "p", attachments: [])
        }
        #expect(other.log("calls.txt") == "run\n", "other failures are not retried")

        let always = try StubCLI("claude", body: #"echo run >> "$log/calls.txt"; echo "error: unknown option '--thinking-display'" >&2; exit 1"#)
        for _ in 0..<2 { _ = try? await ClaudeCLIReader(runner: always.runner).read(image: image, prompt: "p", attachments: []) }
        #expect(always.log("calls.txt") == "run\nrun\nrun\n", "no retry once the flag is no longer sent")
    }

    @Test func claudeFailureAfterReasoningIsNotSignedOut() async throws {
        // The CLI writes errors to stdout only, next to event ids and reasoning that can contain sign-in markers.
        for (id, thinking, error) in [("msg_401abc", "Reading the dates.", "API Error: 529 overloaded"),
                                      ("msg_7f2", "A note about a login reminder.", "API Error: 500")] {
            let stub = try StubCLI("claude", body: """
            echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"\(thinking)"}},"uuid":"\(id)"}'
            echo '{"type":"result","subtype":"success","is_error":true,"result":"\(error)"}'
            exit 1
            """)
            await #expect(throws: ReaderFailure("Claude exited 1")) {
                try await ClaudeCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: [])
            }
        }
    }

    @Test func stdoutLinesArriveAsTheyAreWrittenAcrossReads() async throws {
        // A handshake, not a clock: the tool waits (up to 5 s) for the `go` file the callback writes on the first line,
        // so lines delivered only at exit print "late" instead of "second". The sleeps only split the writes.
        let stub = try StubCLI("claude", body: #"""
        printf '{"a":'; sleep 0.2; printf '1}\n'
        i=0; while [ ! -f go ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done
        if [ -f go ]; then printf 'second\npar'; else printf 'late\npar'; fi
        sleep 0.2; printf 'tial'
        """#)
        let runner = stub.runner
        let exe = try #require(await runner.locate("claude"))
        let lines = OSAllocatedUnfairLock(initialState: [String]())
        let result = try await CLIRunner.withScratchDirectory { dir in
            try await runner.run(exe, [], in: dir, timeout: .seconds(20)) { line in
                lines.withLock { $0.append(line) }
                if line == #"{"a":1}"# { FileManager.default.createFile(atPath: dir.appending(path: "go").path, contents: nil) }
            }
        }
        #expect(lines.withLock { $0 } == [#"{"a":1}"#, "second", "partial"],
                "the first line came while the tool ran; split on newlines, partial lines joined, the tail at exit")
        #expect(result.stdoutText == "{\"a\":1}\nsecond\npartial", "stdout is still collected")
    }

    @Test func locateRejectsPaths() async {
        #expect(await CLIRunner().locate("../bin/sh") == nil)
    }
}
