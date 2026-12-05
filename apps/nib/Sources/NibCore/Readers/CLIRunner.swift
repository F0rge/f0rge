import Darwin
import Foundation

public struct CLIResult: Sendable {
    public var status: Int32
    public var stdout: Data
    public var stderr: Data

    public var stdoutText: String { String(decoding: stdout, as: UTF8.self) }
    public var stderrText: String { String(decoding: stderr, as: UTF8.self) }
}

/// Runs a command-line tool safely: an explicit executable URL, arguments as an array (never a shell string),
/// a scrubbed environment, a private scratch working directory, its own process group, a timeout and capped output.
public struct CLIRunner: Sendable {
    /// Where to look for tools. `nil` means the default search (Homebrew, /usr/local, ~/.local, login-shell PATH).
    public var searchDirectories: [URL]?
    /// Bytes kept per stream; the rest is read and dropped so the child never blocks.
    public var outputCap: Int
    /// How long output is still read after the tool exits. A background child still holding the pipes after that is killed.
    public var drainGrace: Duration = .seconds(2)

    public init(searchDirectories: [URL]? = nil, outputCap: Int = 8 << 20) {
        self.searchDirectories = searchDirectories
        self.outputCap = outputCap
    }

    /// The first executable file named `name` in the search directories, or nil when not installed.
    /// The first default search runs the login shell once (5 s deadline), off the caller's actor.
    public func locate(_ name: String) async -> URL? {
        guard !name.contains("/") else { return nil }
        let directories: [URL]
        if let searchDirectories { directories = searchDirectories } else { directories = await Self.defaultDirectories() }
        for dir in directories {
            let url = dir.appending(path: name)
            if FileManager.default.isExecutableFile(atPath: url.path) { return url }
        }
        return nil
    }

    /// Runs `executable` with `arguments` in `directory`. `stdin` is passed through a 0600 file in that directory
    /// (keeps prompt text out of `ps` and avoids pipe deadlocks). Timeout and launch failure throw `ReaderError.unavailable`.
    /// Timeout and cancellation signal the whole process group: SIGTERM, then SIGKILL after two seconds.
    /// `onStdoutLine` gets each stdout line (without its newline) as it arrives, on a background thread, past the cap too;
    /// a last line without a newline comes at exit.
    public func run(_ executable: URL, _ arguments: [String], stdin: Data? = nil, in directory: URL,
                    timeout: Duration, onStdoutLine: (@Sendable (String) -> Void)? = nil) async throws -> CLIResult {
        let name = executable.lastPathComponent
        var stdinPath = "/dev/null"
        if let stdin {
            let file = directory.appending(path: ".stdin")
            try Self.writePrivate(stdin, to: file)
            stdinPath = file.path
        }
        let child = try Child.spawn(executable.path, arguments, environment: Self.environment(for: executable),
                                    directory: directory.path, stdin: stdinPath, name: name)
        async let out = child.drain(child.stdout, cap: outputCap, onLine: onStdoutLine)
        async let err = child.drain(child.stderr, cap: outputCap)

        let status = await withTaskCancellationHandler {
            child.startWatchdog(after: timeout)
            let status = await child.wait()
            child.exited(grace: drainGrace)
            return status
        } onCancel: {
            child.stop()
        }
        child.cancelWatchdog()
        let (stdout, outLate) = await out, (stderr, errLate) = await err
        if outLate || errLate { child.killGroup() } // a background child kept the pipes open past the grace period
        if child.timedOut { throw ReaderError.unavailable("\(name) timed out after \(timeout)") }
        return CLIResult(status: status, stdout: stdout, stderr: stderr)
    }

    /// Creates a private (0700) temporary directory, runs `body` in it and deletes it afterwards.
    public static func withScratchDirectory<T>(_ body: (URL) async throws -> T) async throws -> T {
        let dir = FileManager.default.temporaryDirectory.appending(path: "nib-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        defer { try? FileManager.default.removeItem(at: dir) }
        return try await body(dir)
    }

    /// Deletes `nib-<UUID>` scratch folders older than `age` that a crash or force quit left behind. Call at launch.
    /// No reader run outlives its ten-minute timeout, so an hour-old folder is never in use.
    public static func removeStaleScratchDirectories(olderThan age: TimeInterval = 3600,
                                                     in parent: URL = FileManager.default.temporaryDirectory) {
        let fm = FileManager.default
        let cutoff = Date().addingTimeInterval(-age)
        let items = (try? fm.contentsOfDirectory(at: parent, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        for url in items {
            let name = url.lastPathComponent
            guard name.hasPrefix("nib-"), UUID(uuidString: String(name.dropFirst("nib-".count))) != nil,
                  let modified = try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate,
                  modified < cutoff else { continue }
            try? fm.removeItem(at: url)
        }
    }

    static func writePrivate(_ data: Data, to url: URL) throws {
        guard FileManager.default.createFile(atPath: url.path, contents: data, attributes: [.posixPermissions: 0o600]) else {
            throw ReaderFailure("Could not write \(url.lastPathComponent)")
        }
    }

    static let signedOutMarkers = ["not logged in", "log in", "login", "sign in", "unauthorized", "401"]

    /// A tool's non-zero exit. Not installed (exit 127) or signed out make the reader unavailable, so its pages retry later;
    /// anything else is a failed read. The output is only matched against fixed markers, never copied into the error.
    static func failure(_ tool: String, _ result: CLIResult) -> any Error {
        if result.status == 127 { return ReaderError.unavailable("\(tool) is not installed") }
        let detail = (result.stderrText.isEmpty ? result.stdoutText : result.stderrText).lowercased()
        if signedOutMarkers.contains(where: detail.contains) { return ReaderError.unavailable("\(tool) is signed out") }
        return ReaderFailure("\(tool) exited \(result.status)")
    }

    // MARK: - Discovery and environment

    static let fixedDirectories: [URL] = [
        URL(filePath: "/opt/homebrew/bin"),
        URL(filePath: "/usr/local/bin"),
        URL(filePath: NSHomeDirectory()).appending(path: ".local/bin"),
    ]

    private static let directoryCache = DirectoryCache()

    /// Fixed directories, then the login shell's PATH; looked up once and cached.
    static func defaultDirectories() async -> [URL] { await directoryCache.directories() }

    /// PATH as the user's login shell sets it. A GUI app inherits a bare PATH, so tools installed elsewhere would be missed.
    // ponytail: runs the login shell with a fixed script (no input interpolated) through `run`, so it gets the same
    // process group, scrubbed environment and 5 s deadline as any tool; `-l` reads .zprofile, not .zshrc.
    static func loginShellPath() async -> [String] {
        guard let pw = getpwuid(getuid()), let shell = pw.pointee.pw_shell.map({ String(cString: $0) }),
              shell.hasPrefix("/"), FileManager.default.isExecutableFile(atPath: shell) else { return [] }
        let result = try? await withScratchDirectory {
            try await CLIRunner(searchDirectories: []).run(URL(filePath: shell), ["-l", "-c", "printf %s \"$PATH\""],
                                                         in: $0, timeout: .seconds(5))
        }
        guard let result, result.status == 0 else { return [] }
        return String(decoding: result.stdout.prefix(64 << 10), as: UTF8.self).split(separator: ":").map(String.init).filter { $0.hasPrefix("/") }
    }

    /// Only what the CLIs need: no API keys or other secrets from `base` (the app's environment) reach the child.
    static func environment(for executable: URL, base: [String: String] = ProcessInfo.processInfo.environment) -> [String: String] {
        let keep: Set = ["HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL", "CODEX_HOME", "CLAUDE_CONFIG_DIR"]
        var env = base.filter { keep.contains($0.key) }
        env["HOME"] = env["HOME"] ?? NSHomeDirectory()
        let path = [executable.deletingLastPathComponent().path] + fixedDirectories.map(\.path) + ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        env["PATH"] = path.joined(separator: ":")
        env["NO_COLOR"] = "1"
        return env
    }
}

/// The default search directories, computed by the first caller and shared.
private actor DirectoryCache {
    private var task: Task<[URL], Never>?

    func directories() async -> [URL] {
        if task == nil {
            task = Task {
                var seen = Set<String>()
                let login = await CLIRunner.loginShellPath().map { URL(filePath: $0) }
                return (CLIRunner.fixedDirectories + login).filter { seen.insert($0.path).inserted }
            }
        }
        return await task!.value
    }
}

/// A tool spawned with `posix_spawn` as the leader of its own process group, with its stdout and stderr pipe read ends.
/// Foundation's `Process` cannot start a process group, and signalling only the direct child would leave a grandchild
/// holding stdout, so `run` would hang until it exited.
// ponytail: only the pid, fds and lock-guarded flags cross threads.
private final class Child: @unchecked Sendable {
    let pid: pid_t
    let stdout: Int32
    let stderr: Int32
    private let lock = NSLock()
    private var reaped = false
    private var didTimeOut = false
    private var drainDeadline: ContinuousClock.Instant?
    private var watchdog: DispatchWorkItem?

    private init(pid: pid_t, stdout: Int32, stderr: Int32) {
        self.pid = pid
        self.stdout = stdout
        self.stderr = stderr
    }

    static func spawn(_ path: String, _ arguments: [String], environment: [String: String], directory: String, stdin: String,
                      name: String) throws -> Child {
        var out: [Int32] = [-1, -1], err: [Int32] = [-1, -1]
        guard pipe(&out) == 0 else { throw ReaderError.unavailable("Could not start \(name)") }
        guard pipe(&err) == 0 else {
            out.forEach { close($0) }
            throw ReaderError.unavailable("Could not start \(name)")
        }
        // Close-on-exec in the parent, so tools spawned elsewhere in the app never inherit these pipes.
        (out + err).forEach { _ = fcntl($0, F_SETFD, FD_CLOEXEC) }
        defer { close(out[1]); close(err[1]) } // the parent's write ends; the child keeps its own copies

        var actions: posix_spawn_file_actions_t?
        posix_spawn_file_actions_init(&actions)
        defer { posix_spawn_file_actions_destroy(&actions) }
        posix_spawn_file_actions_addopen(&actions, 0, stdin, O_RDONLY, 0)
        posix_spawn_file_actions_adddup2(&actions, out[1], 1)
        posix_spawn_file_actions_adddup2(&actions, err[1], 2)
        posix_spawn_file_actions_addchdir_np(&actions, directory)

        var attr: posix_spawnattr_t?
        posix_spawnattr_init(&attr)
        defer { posix_spawnattr_destroy(&attr) }
        // Own process group; only fds 0-2 survive exec; default signal handling and an empty mask, whatever the app set.
        posix_spawnattr_setflags(&attr, Int16(POSIX_SPAWN_SETPGROUP | POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGDEF | POSIX_SPAWN_SETSIGMASK))
        posix_spawnattr_setpgroup(&attr, 0)
        var defaults = sigset_t(), mask = sigset_t()
        sigemptyset(&defaults)
        for signal in [SIGPIPE, SIGINT, SIGTERM, SIGHUP] { sigaddset(&defaults, signal) }
        sigemptyset(&mask)
        posix_spawnattr_setsigdefault(&attr, &defaults)
        posix_spawnattr_setsigmask(&attr, &mask)

        let argv = ([path] + arguments).map { strdup($0) } + [nil]
        let envp = environment.map { strdup("\($0.key)=\($0.value)") } + [nil]
        defer { (argv + envp).forEach { free($0) } }
        var pid: pid_t = 0
        guard posix_spawn(&pid, path, &actions, &attr, argv, envp) == 0 else {
            close(out[0])
            close(err[0])
            throw ReaderError.unavailable("Could not start \(name)")
        }
        return Child(pid: pid, stdout: out[0], stderr: err[0])
    }

    var timedOut: Bool { lock.withLock { didTimeOut } }

    /// The exit status, or the signal number when a signal ended it (as `Process.terminationStatus` reports).
    func wait() async -> Int32 {
        await withCheckedContinuation { c in
            // ponytail: a blocking waitpid on a GCD thread (not the cooperative pool) for the life of the tool.
            DispatchQueue.global().async { [self] in
                var status: Int32 = 0
                while waitpid(pid, &status, 0) == -1, errno == EINTR {}
                lock.withLock { reaped = true }
                c.resume(returning: status & 0x7f == 0 ? (status >> 8) & 0xff : status & 0x7f)
            }
        }
    }

    /// Starts the drain grace period once the tool has exited.
    func exited(grace: Duration) { lock.withLock { drainDeadline = .now + grace } }

    /// Reads `fd` to EOF, or until the grace period after exit runs out (`late`), keeping at most `cap` bytes.
    /// `onLine` gets every complete line as it arrives, then any unterminated tail.
    func drain(_ fd: Int32, cap: Int, onLine: (@Sendable (String) -> Void)? = nil) async -> (data: Data, late: Bool) {
        await withCheckedContinuation { c in
            DispatchQueue.global().async { [self] in
                var data = Data(), late = false, line: [UInt8] = []
                var buffer = [UInt8](repeating: 0, count: 64 << 10)
                while true {
                    var p = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
                    let ready = poll(&p, 1, 100)
                    if ready > 0 {
                        let n = read(fd, &buffer, buffer.count)
                        if n == 0 || (n < 0 && errno != EINTR && errno != EAGAIN) { break }
                        if n > 0, data.count < cap { data.append(contentsOf: buffer[0..<min(n, cap - data.count)]) }
                        if n > 0, let onLine {
                            line += buffer[0..<n]
                            var start = 0
                            while let end = line[start...].firstIndex(of: UInt8(ascii: "\n")) {
                                onLine(String(decoding: line[start..<end], as: UTF8.self))
                                start = end + 1
                            }
                            line.removeFirst(start)
                            // ponytail: a line longer than the cap is dropped; its tail arrives as a broken line.
                            if line.count > cap { line.removeAll() }
                        }
                    } else if ready < 0, errno != EINTR {
                        break
                    }
                    if lock.withLock({ drainDeadline.map { ContinuousClock.now >= $0 } ?? false }) { late = true; break }
                }
                if let onLine, !line.isEmpty { onLine(String(decoding: line, as: UTF8.self)) }
                close(fd)
                c.resume(returning: (data, late))
            }
        }
    }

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

    /// SIGTERM to the group, then SIGKILL after two seconds for anything that ignored it.
    func stop() {
        guard !lock.withLock({ reaped }) else { return }
        kill(-pid, SIGTERM)
        DispatchQueue.global().asyncAfter(deadline: .now() + 2) { [self] in killGroup() }
    }

    // ponytail: the group id stays reserved while any member lives; once it is empty this is ESRCH. Reuse of the
    // number for a new group within these seconds is the remaining (negligible) risk.
    func killGroup() { kill(-pid, SIGKILL) }
}
