import Foundation
import Testing
@testable import NibCore

/// Answers every request from `handler` and records the last request and body.
final class StubProtocol: URLProtocol {
    // ponytail: shared static state, so the suite using it is serialized.
    nonisolated(unsafe) static var handler: (URLRequest) -> (Int, Data) = { _ in (500, Data()) }
    nonisolated(unsafe) static var lastRequest: URLRequest?
    nonisolated(unsafe) static var lastBody: [String: Any] = [:]

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    override func startLoading() {
        Self.lastRequest = request
        if let stream = request.httpBodyStream {
            stream.open()
            var data = Data()
            var buf = [UInt8](repeating: 0, count: 65536)
            while stream.hasBytesAvailable { let n = stream.read(&buf, maxLength: buf.count); if n <= 0 { break }; data.append(buf, count: n) }
            stream.close()
            Self.lastBody = (try? JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:]
        }
        let (code, data) = Self.handler(request)
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: code, httpVersion: nil, headerFields: nil)!,
                            cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }

    static var session: URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubProtocol.self]
        return URLSession(configuration: config)
    }
}

@Suite(.serialized) final class HTTPReaderTests {
    let image: URL
    init() throws { image = try Synthetic.writeJPEG(Synthetic.page(["Water the plants"])) }
    deinit { Synthetic.remove(image) }

    @Test func ollamaSendsDeterministicRequestAndReadsReply() async throws {
        StubProtocol.handler = { _ in (200, Data(#"{"message":{"role":"assistant","content":"• Water the plants"}}"#.utf8)) }
        let reader = OllamaReader(session: StubProtocol.session)
        let text = try await reader.read(image: image, prompt: "Transcribe", attachments: [image])
        #expect(text == "• Water the plants")
        #expect(StubProtocol.lastRequest?.url?.absoluteString == "http://127.0.0.1:11434/api/chat")
        let body = StubProtocol.lastBody
        #expect(body["model"] as? String == "gemma4:31b-it-qat")
        #expect(body["think"] as? Bool == false)
        #expect(body["stream"] as? Bool == false)
        #expect((body["options"] as? [String: Any])?["temperature"] as? Int == 0)
        #expect((body["options"] as? [String: Any])?["num_ctx"] as? Int == 16384)
        #expect(body["keep_alive"] as? String == "3m")
        let message = (body["messages"] as? [[String: Any]])?.first
        #expect((message?["images"] as? [String])?.count == 2)
        #expect(message?["content"] as? String == "Transcribe")
    }

    @Test func ollamaRefusesACutOffReading() async throws {
        StubProtocol.handler = { _ in (200, Data(#"{"message":{"role":"assistant","content":"• Water"},"done_reason":"length"}"#.utf8)) }
        await #expect(throws: ReaderFailure.self) {
            try await OllamaReader(session: StubProtocol.session).read(image: self.image, prompt: "p", attachments: [])
        }
        #expect(OllamaReader.contextTokens(images: 2) == 16384)
        #expect(OllamaReader.contextTokens(images: 14) == 22528)
        #expect(OllamaReader.contextTokens(images: 40) == 32768)
    }

    @Test func ollamaGetsMetadataFreeDownscaledCopies() async throws {
        let photo = try Synthetic.writePhotoWithLocation()
        defer { Synthetic.remove(photo) }
        StubProtocol.handler = { _ in (200, Data(#"{"message":{"role":"assistant","content":"ok"}}"#.utf8)) }
        _ = try await OllamaReader(session: StubProtocol.session).read(image: photo, prompt: "p", attachments: [photo])
        let images = ((StubProtocol.lastBody["messages"] as? [[String: Any]])?.first?["images"] as? [String]) ?? []
        #expect(images.count == 2)
        for base64 in images {
            let data = try #require(Data(base64Encoded: base64))
            let sent = try #require(Synthetic.inspect(data))
            #expect(!sent.gps && !sent.exif && !sent.tiff)
            #expect(sent.longEdge == 2000)
        }
    }

    @Test func errorsNeverCarryTheResponseBody() async throws {
        StubProtocol.handler = { _ in (400, Data(#"{"error":"echo of private page words"}"#.utf8)) }
        await #expect(throws: ReaderFailure("Ollama HTTP 400")) {
            try await OllamaReader(session: StubProtocol.session).read(image: image, prompt: "p", attachments: [])
        }
    }

    @Test func ollamaMissingModelIsOffline() async throws {
        StubProtocol.handler = { _ in (404, Data(#"{"error":"model not found"}"#.utf8)) }
        await #expect(throws: ReaderError.unavailable("Ollama has no model gemma4:31b-it-qat")) {
            try await OllamaReader(session: StubProtocol.session).read(image: image, prompt: "p", attachments: [])
        }
    }

    @Test func ollamaStatusAndModels() async throws {
        StubProtocol.handler = { request in
            request.url!.path == "/api/version"
                ? (200, Data(#"{"version":"0.40.19"}"#.utf8))
                : (200, Data(#"{"models":[{"name":"gemma4:31b-it-qat","size":18851736234},{"name":"other:7b"}]}"#.utf8))
        }
        let reader = OllamaReader(session: StubProtocol.session)
        #expect(await reader.status() == .running(version: "0.40.19"))
        let models = try await reader.models()
        #expect(models.map(\.name) == ["gemma4:31b-it-qat", "other:7b"])
        #expect(models.map(\.size) == [18_851_736_234, 0])
    }

    @Test func ollamaRequestsRunOneAtATime() async throws {
        // ponytail: shared counters under a lock; the closures run on the cooperative pool.
        nonisolated(unsafe) var inFlight = 0, most = 0
        let lock = NSLock()
        let queue = OllamaQueue()
        let work: @Sendable () async throws -> Int = {
            lock.withLock { inFlight += 1; most = max(most, inFlight) }
            try await Task.sleep(for: .milliseconds(100))
            lock.withLock { inFlight -= 1 }
            return 1
        }
        async let a = queue.run(work), b = queue.run(work), c = queue.run(work)
        #expect(try await a + b + c == 3)
        #expect(lock.withLock { most } == 1)
    }

    @Test func cancellingAQueuedOllamaCallSkipsItAndTheQueueGoesOn() async throws {
        final class Ran: @unchecked Sendable { var names: [String] = []; let lock = NSLock() }
        let ran = Ran(), queue = OllamaQueue()
        func job(_ name: String, sleep: Duration) -> @Sendable () async throws -> String {
            { ran.lock.withLock { ran.names.append(name) }; try await Task.sleep(for: sleep); return name }
        }
        let first = Task { try await queue.run(job("first", sleep: .milliseconds(200))) }
        try await Task.sleep(for: .milliseconds(30))
        let queued = Task { try await queue.run(job("queued", sleep: .zero)) }
        try await Task.sleep(for: .milliseconds(30))
        queued.cancel()
        let last = Task { try await queue.run(job("last", sleep: .zero)) }
        #expect(try await first.value == "first")
        await #expect(throws: CancellationError.self) { try await queued.value }
        #expect(try await last.value == "last")
        #expect(ran.lock.withLock { ran.names } == ["first", "last"], "the cancelled call never ran")

        // Cancelling the running call cancels its work instead of waiting it out.
        let start = Date()
        let long = Task { try await queue.run(job("long", sleep: .seconds(10))) }
        try await Task.sleep(for: .milliseconds(30))
        long.cancel()
        await #expect(throws: CancellationError.self) { try await long.value }
        #expect(Date().timeIntervalSince(start) < 2)
        #expect(try await queue.run(job("after", sleep: .zero)) == "after")
    }

    @Test func connectionRefusedIsOffline() async throws {
        // Nothing listens on port 1.
        let reader = OllamaReader(baseURL: URL(string: "http://127.0.0.1:1")!)
        await #expect(throws: ReaderError.unavailable("Ollama is not reachable")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }
        #expect(await reader.status() == .offline("Ollama is not reachable"))
    }

    @Test func openRouterUsesKeychainKeyAndDataURL() async throws {
        let keychain = Keychain(service: "com.f0rge.nib.test.\(UUID().uuidString)")
        defer { try? keychain.delete(account: Keychain.openRouter) }
        let reader = OpenRouterReader(model: "vendor/vision-model", keychain: keychain, session: StubProtocol.session)
        #expect(reader.status() == .noKey)
        await #expect(throws: ReaderError.unavailable("No OpenRouter key")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }

        try keychain.save("test-key-not-real\n", account: Keychain.openRouter)
        #expect(reader.status() == .signedIn)
        StubProtocol.handler = { _ in (200, Data(#"{"choices":[{"message":{"content":"x Done"}}]}"#.utf8)) }
        #expect(try await reader.read(image: image, prompt: "Transcribe", attachments: []) == "x Done")
        #expect(StubProtocol.lastRequest?.value(forHTTPHeaderField: "Authorization") == "Bearer test-key-not-real")
        let content = ((StubProtocol.lastBody["messages"] as? [[String: Any]])?.first?["content"] as? [[String: Any]]) ?? []
        #expect(((content.first?["image_url"] as? [String: Any])?["url"] as? String)?.hasPrefix("data:image/jpeg;base64,") == true)
        #expect(content.last?["text"] as? String == "Transcribe")
        #expect(StubProtocol.lastBody["temperature"] as? Int == 0)
        let provider = StubProtocol.lastBody["provider"] as? [String: Any]
        #expect(provider?["data_collection"] as? String == "deny")
        #expect(provider?["zdr"] as? Bool == true)

        StubProtocol.handler = { _ in (200, Data(#"{"error":{"message":"model said private words"}}"#.utf8)) }
        await #expect(throws: ReaderFailure("OpenRouter returned an error")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }

        StubProtocol.handler = { _ in (401, Data(#"{"error":{"message":"bad key"}}"#.utf8)) }
        await #expect(throws: ReaderError.unavailable("OpenRouter rejected the key")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }
    }

    @Test func anthropicAPIRequestShapeAndRefusal() async throws {
        let keychain = Keychain(service: "com.f0rge.nib.test.\(UUID().uuidString)")
        defer { try? keychain.delete(account: Keychain.anthropic) }
        try keychain.save("test-key-not-real", account: Keychain.anthropic)
        let reader = AnthropicAPIReader(keychain: keychain, session: StubProtocol.session)

        StubProtocol.handler = { _ in
            (200, Data(#"{"content":[{"type":"thinking","thinking":""},{"type":"text","text":"• Call the plumber"}],"stop_reason":"end_turn"}"#.utf8))
        }
        #expect(try await reader.read(image: image, prompt: "Transcribe", attachments: []) == "• Call the plumber")
        let request = try #require(StubProtocol.lastRequest)
        #expect(request.value(forHTTPHeaderField: "x-api-key") == "test-key-not-real")
        #expect(request.value(forHTTPHeaderField: "anthropic-version") == "2026-10-21")
        #expect(StubProtocol.lastBody["model"] as? String == "claude-opus-5-5")
        #expect(StubProtocol.lastBody["max_tokens"] as? Int == 32000)
        #expect(StubProtocol.lastBody["temperature"] == nil)
        #expect(StubProtocol.lastBody["fallbacks"] == nil)
        #expect(request.value(forHTTPHeaderField: "anthropic-beta") == nil)
        let content = ((StubProtocol.lastBody["messages"] as? [[String: Any]])?.first?["content"] as? [[String: Any]]) ?? []
        #expect(content.first?["type"] as? String == "image")

        let withFallback = AnthropicAPIReader(serverSideFallback: true, keychain: keychain, session: StubProtocol.session)
        _ = try await withFallback.read(image: image, prompt: "Transcribe", attachments: [])
        #expect(StubProtocol.lastBody["fallbacks"] as? String == "default")
        #expect(StubProtocol.lastRequest?.value(forHTTPHeaderField: "anthropic-beta") == "server-side-fallback-2026-07-01")

        StubProtocol.handler = { _ in (200, Data(#"{"content":[],"stop_reason":"refusal"}"#.utf8)) }
        await #expect(throws: ReaderFailure("Claude declined to read this page")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }
        StubProtocol.handler = { _ in (200, Data(#"{"content":[{"type":"text","text":"· Call the"}],"stop_reason":"max_tokens"}"#.utf8)) }
        await #expect(throws: ReaderFailure("Claude's answer was cut off")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }
        StubProtocol.handler = { _ in (529, Data()) }
        await #expect(throws: ReaderError.unavailable("Claude API is busy (HTTP 529)")) {
            try await reader.read(image: image, prompt: "p", attachments: [])
        }
    }
}
