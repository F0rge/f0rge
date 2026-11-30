import Foundation
import UniformTypeIdentifiers

/// Local Ollama at 127.0.0.1:11434. Images go inline as base64; nothing leaves the Mac.
public struct OllamaReader: Reader {
    public var model: String
    public var baseURL: URL
    var session: URLSession

    public init(model: String = "gemma4:31b-it-qat", baseURL: URL = URL(string: "http://127.0.0.1:11434")!,
                session: URLSession = .shared) {
        self.model = model
        self.baseURL = baseURL
        self.session = session
    }

    public var name: String { model }

    /// A bounded context so the KV cache stays small next to a ~19 GB model (Gemma 4 allows 262K, which Ollama may
    /// otherwise size by memory): 16K covers the prompt, example transcripts, a page of reply and about eight images
    /// (~1K tokens each at Gemma 4's largest image budget); more example pages or crops grow it, up to 32K.
    static func contextTokens(images: Int) -> Int { min(32768, max(16384, 8192 + 1024 * images)) }
    /// Unload the model soon after the last page instead of holding ~20 GB; pages read back to back keep it loaded.
    static let keepAlive = "3m"

    public func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        let images = try await ReaderImages.withCopies(of: image, attachments) { _, copies in try copies.map(HTTP.base64) }
        return try await Self.chat(baseURL, session, model: model, prompt: prompt, images: images,
                                   options: ["temperature": 0, "num_ctx": Self.contextTokens(images: images.count)])
    }

    /// Ollama cloud models (`gpt-oss:120b-cloud`, `…:cloud`) run on ollama.com: pages never go to them.
    static func isCloud(_ model: String) -> Bool {
        let m = model.lowercased()
        return m.hasSuffix("-cloud") || m.hasSuffix(":cloud")
    }

    /// One `/api/chat` turn through `OllamaQueue`, `images` as base64. A cloud model is refused before any request.
    /// - Parameter status: maps a non-2xx status to the caller's error (it must throw for those); by default a 404 (model
    ///   not installed) and a busy server are `ReaderError.unavailable`, anything else a `ReaderFailure`.
    static func chat(_ baseURL: URL, _ session: URLSession, model: String, prompt: String, images: [String],
                     options: [String: Any], status: ((Int) throws -> Void)? = nil) async throws -> String {
        if isCloud(model) { throw ReaderError.unavailable("\(model) runs in Ollama's cloud; Nib only sends pages to local models") }
        let body: [String: Any] = [
            "model": model, "stream": false, "think": false, "keep_alive": keepAlive, "options": options,
            "messages": [["role": "user", "content": prompt, "images": images]],
        ]
        let request = try HTTP.post(baseURL.appending(path: "api/chat"), body)
        let (data, response) = try await OllamaQueue.shared.run { try await HTTP.send(request, session, "Ollama") }
        if let status, !(200..<300).contains(response.statusCode) { try status(response.statusCode) }
        if response.statusCode == 404 { throw ReaderError.unavailable("Ollama has no model \(model)") }
        try HTTP.check(response, data, "Ollama")
        struct Reply: Decodable {
            struct Message: Decodable { var content: String }
            var message: Message, done_reason: String?
        }
        let reply = try HTTP.decode(Reply.self, data, "Ollama")
        // Hitting the context or token limit cuts the answer short; never use a truncated answer as a normal one.
        if reply.done_reason == "length" { throw ReaderFailure("\(model)'s answer was cut off") }
        return reply.message.content
    }

    /// `.running(version:)` when the server answers, otherwise `.offline`.
    public func status() async -> ReaderStatus {
        struct Version: Decodable { var version: String }
        do {
            let (data, response) = try await HTTP.send(HTTP.get(baseURL.appending(path: "api/version")), session, "Ollama")
            try HTTP.check(response, data, "Ollama")
            return .running(version: try HTTP.decode(Version.self, data, "Ollama").version)
        } catch let ReaderError.unavailable(reason) {
            return .offline(reason)
        } catch {
            return .offline(error.localizedDescription)
        }
    }

    /// Installed local models and their size on disk in bytes (about what loading takes), for the model picker.
    /// Cloud models (a `remote_host` or `remote_model`, or a cloud name) are left out: they would send pages off the Mac.
    public func models() async throws -> [(name: String, size: Int64)] {
        struct Tags: Decodable {
            struct Model: Decodable { var name: String; var size: Int64?; var remote_host: String?; var remote_model: String? }
            var models: [Model]
        }
        let (data, response) = try await HTTP.send(HTTP.get(baseURL.appending(path: "api/tags")), session, "Ollama")
        try HTTP.check(response, data, "Ollama")
        return try HTTP.decode(Tags.self, data, "Ollama").models
            .filter { $0.remote_host == nil && $0.remote_model == nil && !Self.isCloud($0.name) }
            .map { ($0.name, $0.size ?? 0) }
    }
}

/// One Ollama request at a time, app-wide: two at once can load a second context (or model) and stall a 32 GB Mac.
actor OllamaQueue {
    static let shared = OllamaQueue()
    private var tail: Task<Void, Never>?

    /// Runs `work` after every earlier call has finished. Cancelling the caller cancels its work: a queued call never
    /// starts, a running one sees cancellation (URLSession stops the request). Either way the next call still runs.
    func run<T: Sendable>(_ work: @escaping @Sendable () async throws -> T) async throws -> T {
        let previous = tail
        let task = Task {
            await previous?.value
            try Task.checkCancellation()
            return try await work()
        }
        tail = Task { _ = try? await task.value } // finishes however `task` ends, so the queue never stalls
        return try await withTaskCancellationHandler { try await task.value } onCancel: { task.cancel() }
    }
}

/// OpenRouter's OpenAI-compatible chat completions, key from the Keychain.
public struct OpenRouterReader: Reader {
    public var model: String
    public var keychain: Keychain
    var endpoint = URL(string: "https://openrouter.ai/api/v1/chat/completions")!
    var session: URLSession

    /// - Parameter model: an OpenRouter model id with vision, e.g. "vendor/model".
    public init(model: String, keychain: Keychain = Keychain(), session: URLSession = .shared) {
        self.model = model
        self.keychain = keychain
        self.session = session
    }

    public var name: String { model }

    public func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        guard let key = try keychain.read(account: Keychain.openRouter) else { throw ReaderError.unavailable("No OpenRouter key") }
        let images: [[String: Any]] = try await ReaderImages.withCopies(of: image, attachments) { _, copies in
            try copies.map { ["type": "image_url", "image_url": ["url": "data:\(HTTP.mimeType($0));base64,\(try HTTP.base64($0))"]] }
        }
        // Route only to providers that neither train on nor retain the page (zero data retention).
        let body: [String: Any] = [
            "model": model, "temperature": 0,
            "provider": ["data_collection": "deny", "zdr": true],
            "messages": [["role": "user", "content": images + [["type": "text", "text": prompt]]]],
        ]
        var request = try HTTP.post(endpoint, body)
        request.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization")
        let (data, response) = try await HTTP.send(request, session, "OpenRouter")
        try HTTP.check(response, data, "OpenRouter")
        struct Reply: Decodable {
            struct Choice: Decodable { struct Message: Decodable { var content: String? }; var message: Message }
            struct Failure: Decodable {}
            var choices: [Choice]?
            var error: Failure?
        }
        let reply = try HTTP.decode(Reply.self, data, "OpenRouter")
        if reply.error != nil { throw ReaderFailure("OpenRouter returned an error") }
        guard let text = reply.choices?.first?.message.content else { throw ReaderFailure("OpenRouter returned no text") }
        return text
    }

    /// Key presence only; a rejected key shows up as "offline" on the first read.
    public func status() -> ReaderStatus { HTTP.keyStatus(keychain, Keychain.openRouter) }
}

/// The Claude Messages API with a Keychain-stored key (the API-key alternative to the Claude CLI).
public struct AnthropicAPIReader: Reader {
    public static let defaultModel = "claude-opus-5-5"
    /// Opus 5.5 always thinks (adaptive) and its thinking counts against `max_tokens`, so this leaves room for thinking plus
    /// a page of a few thousand tokens. The model allows 128K, but larger values need streaming to stay inside one request.
    static let maxTokens = 32000
    public var model: String
    /// Server-side refusal fallback: a page the model declines is re-run on another Claude model Anthropic
    /// picks for the refusal category (beta). Off by default because journal pages are private; turn it on
    /// only by choice.
    public var serverSideFallback: Bool
    public var keychain: Keychain
    var endpoint = URL(string: "https://api.anthropic.com/v1/messages")!
    var session: URLSession

    public init(model: String = AnthropicAPIReader.defaultModel, serverSideFallback: Bool = false, keychain: Keychain = Keychain(),
                session: URLSession = .shared) {
        self.model = model
        self.serverSideFallback = serverSideFallback
        self.keychain = keychain
        self.session = session
    }

    public var name: String { model }

    public func read(image: URL, prompt: String, attachments: [URL]) async throws -> String {
        guard let key = try keychain.read(account: Keychain.anthropic) else { throw ReaderError.unavailable("No Claude API key") }
        let images: [[String: Any]] = try await ReaderImages.withCopies(of: image, attachments) { _, copies in
            try copies.map { ["type": "image", "source": ["type": "base64", "media_type": HTTP.mimeType($0), "data": try HTTP.base64($0)]] }
        }
        // No temperature: API version 2026-10-21 rejects sampling parameters.
        var body: [String: Any] = [
            "model": model, "max_tokens": Self.maxTokens,
            "messages": [["role": "user", "content": images + [["type": "text", "text": prompt]]]],
        ]
        if serverSideFallback { body["fallbacks"] = "default" }
        var request = try HTTP.post(endpoint, body)
        request.setValue(key, forHTTPHeaderField: "x-api-key")
        request.setValue("2026-10-21", forHTTPHeaderField: "anthropic-version")
        if serverSideFallback { request.setValue("server-side-fallback-2026-07-01", forHTTPHeaderField: "anthropic-beta") }
        let (data, response) = try await HTTP.send(request, session, "Claude API")
        try HTTP.check(response, data, "Claude API")
        struct Reply: Decodable {
            struct Block: Decodable { var type: String; var text: String? }
            var content: [Block]
            var stop_reason: String?
        }
        let reply = try HTTP.decode(Reply.self, data, "Claude API")
        if reply.stop_reason == "refusal" { throw ReaderFailure("Claude declined to read this page") }
        if reply.stop_reason == "max_tokens" { throw ReaderFailure("Claude's answer was cut off") }
        let text = reply.content.filter { $0.type == "text" }.compactMap(\.text).joined()
        guard !text.isEmpty else { throw ReaderFailure("Claude API returned no text") }
        return text
    }

    public func status() -> ReaderStatus { HTTP.keyStatus(keychain, Keychain.anthropic) }
}

/// Request building and error mapping shared by the HTTP readers.
enum HTTP {
    static func post(_ url: URL, _ body: [String: Any]) throws -> URLRequest {
        var r = URLRequest(url: url, timeoutInterval: 600)
        r.httpMethod = "POST"
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        r.httpBody = try JSONSerialization.data(withJSONObject: body)
        return r
    }

    static func get(_ url: URL) -> URLRequest { URLRequest(url: url, timeoutInterval: 10) }

    /// Connection-level failures (refused, no route, timed out) mean the reader is offline.
    static func send(_ request: URLRequest, _ session: URLSession, _ service: String) async throws -> (Data, HTTPURLResponse) {
        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else { throw ReaderFailure("\(service): not an HTTP response") }
            return (data, http)
        } catch let error as URLError {
            let offline: Set<URLError.Code> = [.cannotConnectToHost, .cannotFindHost, .notConnectedToInternet,
                                                .networkConnectionLost, .timedOut, .dnsLookupFailed, .secureConnectionFailed]
            if offline.contains(error.code) { throw ReaderError.unavailable("\(service) is not reachable") }
            throw error
        }
    }

    /// Key rejected, out of credit, rate limited or server down → offline (retry later); anything else is a failed read.
    static func check(_ response: HTTPURLResponse, _ data: Data, _ service: String) throws {
        let code = response.statusCode
        switch code {
        case 200..<300: return
        case 401, 403: throw ReaderError.unavailable("\(service) rejected the key")
        case 402: throw ReaderError.unavailable("\(service) is out of credit")
        case 429, 500...: throw ReaderError.unavailable("\(service) is busy (HTTP \(code))")
        default:
            throw ReaderFailure("\(service) HTTP \(code)") // never the body: it can echo the request or model output
        }
    }

    static func decode<T: Decodable>(_ type: T.Type, _ data: Data, _ service: String) throws -> T {
        do { return try JSONDecoder().decode(type, from: data) } catch { throw ReaderFailure("\(service) sent an unexpected reply") }
    }

    static func base64(_ url: URL) throws -> String { try Data(contentsOf: url).base64EncodedString() }

    static func mimeType(_ url: URL) -> String {
        UTType(filenameExtension: url.pathExtension.lowercased())?.preferredMIMEType ?? "image/jpeg"
    }

    static func keyStatus(_ keychain: Keychain, _ account: String) -> ReaderStatus {
        ((try? keychain.read(account: account)) ?? nil) == nil ? .noKey : .signedIn
    }
}
