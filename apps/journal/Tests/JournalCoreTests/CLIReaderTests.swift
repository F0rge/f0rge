import Foundation
import Testing
@testable import JournalCore

/// A temp directory holding a stub `codex` or `claude` shell script; it logs its arguments, stdin and environment there.
struct StubCLI {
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
        \(body)
        """
        let url = dir.appending(path: name)
        try script.write(to: url, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: url.path)
    }

    var runner: CLIRunner { CLIRunner(searchDirectories: [dir]) }
    func log(_ name: String) -> String { (try? String(contentsOf: dir.appending(path: name), encoding: .utf8)) ?? "" }
}

struct CLIReaderTests {
    let image: URL
    init() throws { image = try Synthetic.writeJPEG(Synthetic.page(["Pay the rent"])) }

    /// Writes "answer" to the file after `-o`.
    static let codexSuccess = """
    out=""
    while [ $# -gt 0 ]; do [ "$1" = "-o" ] && out="$2"; shift; done
    printf '• Pay the rent' > "$out"
    """

    @Test func codexReadsFinalMessageWithLockedDownFlags() async throws {
        setenv("JOURNAL_TEST_SECRET", "should-not-leak", 1)
        let stub = try StubCLI("codex", body: Self.codexSuccess)
        let reader = CodexCLIReader(runner: stub.runner)
        let text = try await reader.read(image: image, prompt: "Transcribe this page", attachments: [image])
        #expect(text == "• Pay the rent")

        let args = stub.log("args.txt").split(separator: "\n").map(String.init)
        #expect(args.first == "exec")
        #expect(args.contains("read-only"))
        #expect(args.contains("--ephemeral"))
        #expect(args.contains("--ignore-user-config"))
        #expect(args.contains("shell_tool"))
        #expect(args.filter { $0 == "--image" }.count == 2)
        #expect(args.last == image.path)
        #expect(!args.contains("Transcribe this page"), "the prompt goes on stdin, not argv")
        #expect(stub.log("stdin.txt") == "Transcribe this page")
        let env = stub.log("env.txt")
        #expect(!env.contains("JOURNAL_TEST_SECRET"))
        #expect(env.contains("HOME="))
    }

    @Test func codexSignedOutIsOffline() async throws {
        let stub = try StubCLI("codex", body: "echo 'Error: Not logged in. Run codex login.' >&2; exit 1")
        await #expect(throws: ReaderError.unavailable("Codex is signed out")) {
            try await CodexCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: [])
        }
        #expect(await CodexCLIReader(runner: stub.runner).status() == .notSignedIn)
    }

    @Test func codexOtherFailureCarriesReason() async throws {
        let stub = try StubCLI("codex", body: "echo 'model overloaded' >&2; exit 3")
        await #expect(throws: ReaderError.unavailable("Codex exited 3: model overloaded")) {
            try await CodexCLIReader(runner: stub.runner).read(image: image, prompt: "p", attachments: [])
        }
    }

    @Test func codexStatusSignedIn() async throws {
        let stub = try StubCLI("codex", body: "echo 'Logged in using ChatGPT'")
        #expect(await CodexCLIReader(runner: stub.runner).status() == .signedIn)
        #expect(stub.log("args.txt") == "login\nstatus\n")
    }

    @Test func timeoutStopsTheProcess() async throws {
        let stub = try StubCLI("codex", body: "exec sleep 30")
        let start = ContinuousClock.now
        await #expect(throws: ReaderError.unavailable("codex timed out after 0.5 seconds")) {
            try await CodexCLIReader(runner: stub.runner, timeout: .milliseconds(500)).read(image: image, prompt: "p", attachments: [])
        }
        #expect(ContinuousClock.now - start < .seconds(10))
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
        let exe = try #require(runner.locate("codex"))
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

    @Test func locateRejectsPaths() {
        #expect(CLIRunner().locate("../bin/sh") == nil)
    }
}
