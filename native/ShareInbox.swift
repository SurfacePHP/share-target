import Foundation
import Darwin
import UniformTypeIdentifiers

// Either cancellation closes the reserved file or one provider callback
// takes ownership. No callback can create a file during directory removal.
private final class AttachmentFile: @unchecked Sendable {
    private let lock = NSLock()
    private var fd: Int32

    init(_ target: URL) throws {
        fd = surface_share_open(target.path)
        guard fd >= 0 else { throw CocoaError(.fileWriteUnknown) }
    }

    func take() -> Int32? {
        lock.lock()
        defer { lock.unlock() }
        guard fd >= 0 else { return nil }
        defer { fd = -1 }
        return fd
    }

    func discard() {
        if let unused = take() { Darwin.close(unused) }
    }
}

// Compile into the extension only, with share-import.h as its bridging header.
@MainActor
final class ShareInbox {
    private var task: Task<Void, Never>?
    private var timeout: Task<Void, Never>?
    private var staging: URL?
    private var finished = false
    private var deadline: UInt64 = 0

    func cancel(_ context: NSExtensionContext?) {
        guard !finished else { return }
        task?.cancel()
        finish(context, error: CocoaError(.userCancelled))
    }

    func start(_ context: NSExtensionContext?) {
        guard !finished, task == nil else { return }
        let now = surface_share_now()
        guard now > 0 else {
            finish(context, error: CocoaError(.fileWriteUnknown))
            return
        }
        deadline = now + 120_000_000_000
        task = Task {
            do { try await save(context) }
            catch { finish(context, error: error) }
        }
        timeout = Task { [weak self, deadline] in
            do { try await Task.sleep(nanoseconds: surface_share_remaining(deadline)) }
            catch { return }
            self?.cancel(context)
        }
    }

    private func finish(_ context: NSExtensionContext?, error: Error?) {
        guard !finished else { return }
        finished = true
        timeout?.cancel()
        timeout = nil
        task = nil
        if let staging { try? FileManager.default.removeItem(at: staging) }
        staging = nil
        if let error { context?.cancelRequest(withError: error) }
        else { context?.completeRequest(returningItems: nil) }
    }

    private func checkTime() throws {
        try Task.checkCancellation()
        guard !finished, surface_share_remaining(deadline) > 0 else { throw CancellationError() }
    }

    // AsyncStream ends on task cancellation even if the provider never
    // responds. Only the first result is consumed; late callbacks do nothing.
    private func receive<Value: Sendable>(
        _ request: (@escaping @Sendable (Result<Value, Error>) -> Void) -> Progress?
    ) async throws -> Value {
        try checkTime()
        let (stream, sink) = AsyncStream<Result<Value, Error>>.makeStream(bufferingPolicy: .bufferingOldest(1))
        let progress = request { result in
            sink.yield(result)
            sink.finish()
        }
        defer {
            sink.finish()
            if Task.isCancelled { progress?.cancel() }
        }
        for await result in stream {
            try checkTime()
            return try result.get()
        }
        throw CancellationError()
    }

    private func text(_ provider: NSItemProvider, _ type: UTType) async throws -> String? {
        let isURL = type == .url
        return try await receive { reply in
            provider.loadItem(forTypeIdentifier: type.identifier, options: nil) { item, error in
                if let error {
                    reply(.failure(error))
                } else if isURL {
                    let url = item as? URL
                    reply(.success(url?.isFileURL == false ? url?.absoluteString : nil))
                } else {
                    reply(.success(item as? String))
                }
            }
            return nil
        }
    }

    private func copyFile(_ provider: NSItemProvider, _ type: String, _ target: URL, _ limit: Int32) async throws -> Int {
        try checkTime()
        let file = try AttachmentFile(target)
        defer { file.discard() }
        #if os(iOS)
        try FileManager.default.setAttributes([.protectionKey: FileProtectionType.complete], ofItemAtPath: target.path)
        #endif
        let end = deadline
        return try await receive { reply in
            provider.loadFileRepresentation(forTypeIdentifier: type) { url, error in
                guard let fd = file.take() else { return }
                guard error == nil, let url, url.isFileURL else {
                    Darwin.close(fd)
                    reply(.failure(error ?? CocoaError(.fileReadUnknown)))
                    return
                }
                let size = surface_share_copy(url.path, fd, limit, end)
                if size < 0 { reply(.failure(CocoaError(.fileReadUnknown))) }
                else { reply(.success(Int(size))) }
            }
        }
    }

    private func save(_ context: NSExtensionContext?) async throws {
        try checkTime()
        let fm = FileManager.default
        guard let group = Bundle.main.object(forInfoDictionaryKey: "SurfaceShareGroup") as? String,
              let container = fm.containerURL(forSecurityApplicationGroupIdentifier: group),
              let items = context?.inputItems as? [NSExtensionItem] else {
            throw CocoaError(.fileWriteNoPermission)
        }
        let providers = items.flatMap { $0.attachments ?? [] }
        guard (1...16).contains(providers.count) else { throw CocoaError(.fileReadTooLarge) }
        let inbox = container.appendingPathComponent("SurfaceInbox", isDirectory: true)
        try fm.createDirectory(at: inbox, withIntermediateDirectories: true)
        let info = try inbox.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        guard info.isDirectory == true, info.isSymbolicLink != true else { throw CocoaError(.fileWriteNoPermission) }
        let id = UUID().uuidString.lowercased().replacingOccurrences(of: "-", with: "")
        let temp = inbox.appendingPathComponent("." + id, isDirectory: true)
        var attributes: [FileAttributeKey: Any] = [.posixPermissions: 0o700]
        #if os(iOS)
        attributes[.protectionKey] = FileProtectionType.complete
        #endif
        try fm.createDirectory(at: temp, withIntermediateDirectories: false, attributes: attributes)
        staging = temp
        var files = [[String: Any]]()
        var texts = [String]()
        var remaining = 32 * 1024 * 1024
        for provider in providers {
            try checkTime()
            if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
               !provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier),
               let url = try await text(provider, .url) {
                texts.append(url)
            } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                      let value = try await text(provider, .plainText) {
                texts.append(value)
            } else {
                guard files.count < 8, let type = provider.registeredTypeIdentifiers.first(where: {
                    UTType($0)?.conforms(to: .data) == true && $0 != UTType.fileURL.identifier
                }) else { throw CocoaError(.fileReadUnsupportedScheme) }
                let name = "\(files.count).bin"
                let target = temp.appendingPathComponent(name)
                let bytes = try await copyFile(provider, type, target, Int32(remaining))
                remaining -= bytes
                let mime = UTType(type)?.preferredMIMEType ?? "application/octet-stream"
                guard mime.utf16.count <= 255, mime.rangeOfCharacter(from: .controlCharacters) == nil
                    else { throw CocoaError(.fileReadCorruptFile) }
                files.append(["name": name, "bytes": bytes, "mime": mime])
            }
            if texts.joined(separator: "\n").utf16.count > 65536 { throw CocoaError(.fileReadTooLarge) }
        }
        var share: [String: Any] = ["files": files, "text": NSNull()]
        if !texts.isEmpty { share["text"] = texts.joined(separator: "\n") }
        let data = try JSONSerialization.data(withJSONObject: share)
        guard data.count <= 512 * 1024 else { throw CocoaError(.fileWriteOutOfSpace) }
        let output = temp.appendingPathComponent("share.json")
        #if os(iOS)
        try data.write(to: output, options: [.withoutOverwriting, .completeFileProtection])
        #else
        try data.write(to: output, options: .withoutOverwriting)
        #endif
        // Cancellation and publication both run on the main actor, with no
        // suspension point between this check and publishing the whole item.
        try checkTime()
        let result = surface_share_publish(inbox.path, id, deadline)
        guard result == 0 else {
            if result == ETIMEDOUT { throw CancellationError() }
            if result == ENOSPC { throw CocoaError(.fileWriteOutOfSpace) }
            throw CocoaError(.fileWriteUnknown)
        }
        staging = nil
        finish(context, error: nil)
    }
}
