import Foundation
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

    @Test func locateRejectsPaths() async {
        #expect(await CLIRunner().locate("../bin/sh") == nil)
    }
}
