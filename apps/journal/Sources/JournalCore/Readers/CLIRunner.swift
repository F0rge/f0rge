import Foundation

public struct CLIResult: Sendable {
    public var status: Int32
    public var stdout: Data
    public var stderr: Data

    public var stdoutText: String { String(decoding: stdout, as: UTF8.self) }
    public var stderrText: String { String(decoding: stderr, as: UTF8.self) }
}

/// Runs a command-line tool safely: an explicit executable URL, arguments as an array (never a shell string),
/// a scrubbed environment, a private scratch working directory, a timeout and capped output.
public struct CLIRunner: Sendable {
    /// Where to look for tools. `nil` means the default search (Homebrew, /usr/local, ~/.local, login-shell PATH).
    public var searchDirectories: [URL]?
    /// Bytes kept per stream; the rest is read and dropped so the child never blocks.
    public var outputCap: Int

    public init(searchDirectories: [URL]? = nil, outputCap: Int = 8 << 20) {
        self.searchDirectories = searchDirectories
        self.outputCap = outputCap
    }

    /// The first executable file named `name` in the search directories, or nil when not installed.
    public func locate(_ name: String) -> URL? {
        guard !name.contains("/") else { return nil }
        for dir in searchDirectories ?? Self.defaultDirectories {
            let url = dir.appending(path: name)
            if FileManager.default.isExecutableFile(atPath: url.path) { return url }
        }
        return nil
    }

    /// Runs `executable` with `arguments` in `directory`. `stdin` is passed through a 0600 file in that directory
    /// (keeps prompt text out of `ps` and avoids pipe deadlocks). Timeout and launch failure throw `ReaderError.unavailable`.
    public func run(_ executable: URL, _ arguments: [String], stdin: Data? = nil, in directory: URL,
                    timeout: Duration) async throws -> CLIResult {
        let name = executable.lastPathComponent
        let process = Process()
        process.executableURL = executable
        process.arguments = arguments
        process.currentDirectoryURL = directory
        process.environment = Self.environment(for: executable)
        if let stdin {
            let file = directory.appending(path: ".stdin")
            try Self.writePrivate(stdin, to: file)
            process.standardInput = try FileHandle(forReadingFrom: file)
        } else {
            process.standardInput = FileHandle.nullDevice
        }
        let out = Pipe(), err = Pipe()
        process.standardOutput = out
        process.standardError = err

        let running = Running(process)
        let outData = Self.drain(out.fileHandleForReading, cap: outputCap)
        let errData = Self.drain(err.fileHandleForReading, cap: outputCap)

        let status: Int32 = try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Int32, Error>) in
                process.terminationHandler = { c.resume(returning: $0.terminationStatus) }
                do {
                    // Foundation closes the parent's copy of the pipe write ends after launch, so the drains see EOF on exit.
                    try process.run()
                    running.startWatchdog(after: timeout)
                } catch {
                    process.terminationHandler = nil
                    try? out.fileHandleForWriting.close()
                    try? err.fileHandleForWriting.close()
                    c.resume(throwing: ReaderError.unavailable("Could not start \(name)"))
                }
            }
        } onCancel: {
            running.stop()
        }
        running.cancelWatchdog()
        let result = CLIResult(status: status, stdout: await outData.value, stderr: await errData.value)
        if running.timedOut { throw ReaderError.unavailable("\(name) timed out after \(timeout)") }
        return result
    }

    /// Creates a private (0700) temporary directory, runs `body` in it and deletes it afterwards.
    public static func withScratchDirectory<T>(_ body: (URL) async throws -> T) async throws -> T {
        let dir = FileManager.default.temporaryDirectory.appending(path: "journal-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        defer { try? FileManager.default.removeItem(at: dir) }
        return try await body(dir)
    }

    static func writePrivate(_ data: Data, to url: URL) throws {
        guard FileManager.default.createFile(atPath: url.path, contents: data, attributes: [.posixPermissions: 0o600]) else {
            throw ReaderFailure("Could not write \(url.lastPathComponent)")
        }
    }

    /// A tool's failure as a reader error: sign-in problems and non-zero exits are "offline" with a short reason.
    static func failure(_ tool: String, _ result: CLIResult) -> ReaderError {
        let detail = (result.stderrText.isEmpty ? result.stdoutText : result.stderrText)
        let lower = detail.lowercased()
        if ["not logged in", "log in", "login", "sign in", "unauthorized", "401"].contains(where: lower.contains) {
            return .unavailable("\(tool) is signed out")
        }
        let last = detail.split(whereSeparator: \.isNewline).last.map(String.init) ?? ""
        return .unavailable("\(tool) exited \(result.status)\(last.isEmpty ? "" : ": " + String(last.prefix(200)))")
    }

    // MARK: - Discovery and environment

    static let fixedDirectories: [URL] = [
        URL(filePath: "/opt/homebrew/bin"),
        URL(filePath: "/usr/local/bin"),
        URL(filePath: NSHomeDirectory()).appending(path: ".local/bin"),
    ]

    static let defaultDirectories: [URL] = {
        var seen = Set<String>()
        return (fixedDirectories + loginShellPath().map { URL(filePath: $0) }).filter { seen.insert($0.path).inserted }
    }()

    /// PATH as the user's login shell sets it. A GUI app inherits a bare PATH, so tools installed elsewhere would be missed.
    // ponytail: runs the login shell once with a fixed script (no input interpolated); `-l` reads .zprofile, not .zshrc.
    static func loginShellPath() -> [String] {
        guard let pw = getpwuid(getuid()), let shell = pw.pointee.pw_shell.map({ String(cString: $0) }),
              shell.hasPrefix("/"), FileManager.default.isExecutableFile(atPath: shell) else { return [] }
        let p = Process()
        p.executableURL = URL(filePath: shell)
        p.arguments = ["-l", "-c", "printf %s \"$PATH\""]
        p.standardInput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        let out = Pipe()
        p.standardOutput = out
        guard (try? p.run()) != nil else { return [] }
        let running = Running(p)
        running.startWatchdog(after: .seconds(5))
        let data = (try? out.fileHandleForReading.readToEnd()) ?? Data()
        p.waitUntilExit()
        running.cancelWatchdog()
        return String(decoding: data.prefix(64 << 10), as: UTF8.self).split(separator: ":").map(String.init).filter { $0.hasPrefix("/") }
    }

    /// Only what the CLIs need: no API keys or other secrets from the app's environment reach the child.
    static func environment(for executable: URL) -> [String: String] {
        let keep: Set = ["HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL", "CODEX_HOME", "CLAUDE_CONFIG_DIR"]
        var env = ProcessInfo.processInfo.environment.filter { keep.contains($0.key) }
        env["HOME"] = env["HOME"] ?? NSHomeDirectory()
        let path = [executable.deletingLastPathComponent().path] + fixedDirectories.map(\.path) + ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        env["PATH"] = path.joined(separator: ":")
        env["NO_COLOR"] = "1"
        return env
    }

    // MARK: - Plumbing

    private static func drain(_ handle: FileHandle, cap: Int) -> Task<Data, Never> {
        Task.detached {
            await withCheckedContinuation { c in
                DispatchQueue.global().async {
                    var data = Data()
                    while true {
                        let chunk = handle.availableData
                        if chunk.isEmpty { break }
                        if data.count < cap { data.append(chunk.prefix(cap - data.count)) }
                    }
                    c.resume(returning: data)
                }
            }
        }
    }
}

/// Wraps a Process for the watchdog and cancellation.
// ponytail: Process isn't Sendable; only thread-safe calls (isRunning, terminate, kill) cross threads, guarded by a lock.
private final class Running: @unchecked Sendable {
    private let process: Process
    private let lock = NSLock()
    private var watchdog: DispatchWorkItem?
    private var didTimeOut = false

    init(_ process: Process) { self.process = process }

    var timedOut: Bool { lock.withLock { didTimeOut } }

    func startWatchdog(after timeout: Duration) {
        let item = DispatchWorkItem { [self] in
            lock.withLock { didTimeOut = true }
            stop()
        }
        lock.withLock { watchdog = item }
        let c = timeout.components
        DispatchQueue.global().asyncAfter(deadline: .now() + .seconds(Int(c.seconds)) + .nanoseconds(Int(c.attoseconds / 1_000_000_000)), execute: item)
    }

    func cancelWatchdog() { lock.withLock { watchdog?.cancel() } }

    /// SIGTERM, then SIGKILL after two seconds.
    // ponytail: signals the direct child only. A grandchild that keeps stdout open delays `run` until it exits;
    // both CLIs run as single processes with their shell tools off. Spawn in a new process group if that changes.
    func stop() {
        guard process.isRunning else { return }
        process.terminate()
        let pid = process.processIdentifier
        DispatchQueue.global().asyncAfter(deadline: .now() + 2) { [self] in
            if process.isRunning { kill(pid, SIGKILL) }
        }
    }
}
