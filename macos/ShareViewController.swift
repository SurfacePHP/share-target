import AppKit
import UniformTypeIdentifiers

final class ShareViewController: NSViewController {
    override func loadView() {
        let row = NSStackView(views: [
            NSButton(title: "Cancel", target: self, action: #selector(cancelImport)),
            NSButton(title: "Import shared items", target: self, action: #selector(startImport))
        ])
        row.edgeInsets = NSEdgeInsets(top: 20,left: 20,bottom: 20,right: 20)
        view = row
        preferredContentSize = row.fittingSize
    }
    @objc private func cancelImport() {
        extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
    }
    @objc private func startImport(_ sender: NSButton) {
        sender.isEnabled = false
        Task {
            do {
                try await save()
                extensionContext?.completeRequest(returningItems: nil)
            } catch { extensionContext?.cancelRequest(withError: error) }
        }
    }
    private func save() async throws {
        let fm = FileManager.default
        guard let group = Bundle.main.object(forInfoDictionaryKey: "SurfaceShareGroup") as? String,
              let container = fm.containerURL(forSecurityApplicationGroupIdentifier: group),
              let items = extensionContext?.inputItems as? [NSExtensionItem] else {
            throw CocoaError(.fileWriteNoPermission)
        }
        let inbox = container.appendingPathComponent("SurfaceInbox")
        try fm.createDirectory(at: inbox, withIntermediateDirectories: true)
        let id = UUID().uuidString.lowercased().replacingOccurrences(of: "-", with: "")
        let temp = inbox.appendingPathComponent("." + id)
        try fm.createDirectory(at: temp, withIntermediateDirectories: false)
        defer { try? fm.removeItem(at: temp) }
        var files = [[String: Any]]()
        var texts = [String]()
        var remaining = 32 * 1024 * 1024
        let providers = items.flatMap { $0.attachments ?? [] }
        guard (1...16).contains(providers.count) else { throw CocoaError(.fileReadTooLarge) }
        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
               !provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier),
               let url = try await provider.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL,
               !url.isFileURL {
                texts.append(url.absoluteString)
            } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                      let text = try await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier) as? String {
                texts.append(text)
            } else {
                guard files.count < 8, let type = provider.registeredTypeIdentifiers.first(where: {
                    UTType($0)?.conforms(to: .data) == true && $0 != UTType.fileURL.identifier
                }) else { throw CocoaError(.fileReadUnsupportedScheme) }
                let name = "\(files.count).bin"
                let target = temp.appendingPathComponent(name)
                let limit = remaining
                let bytes: Int = try await withCheckedThrowingContinuation { continuation in
                    provider.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                        do {
                            guard let url, url.isFileURL,
                                  try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
                            else { throw CocoaError(.fileReadUnknown) }
                            let input = try FileHandle(forReadingFrom: url)
                            defer { try? input.close() }
                            guard let data = try input.read(upToCount: limit + 1), data.count <= limit else {
                                throw CocoaError(.fileReadTooLarge)
                            }
                            try data.write(to: target, options: .atomic)
                            continuation.resume(returning: data.count)
                        } catch { continuation.resume(throwing: error) }
                    }
                }
                remaining -= bytes
                files.append(["name":name, "bytes":bytes, "mime":UTType(type)?.preferredMIMEType ?? "application/octet-stream"])
            }
            if texts.joined(separator: "\n").utf16.count > 65536 { throw CocoaError(.fileReadTooLarge) }
        }
        var share: [String: Any] = ["files":files, "text":NSNull()]
        if !texts.isEmpty { share["text"] = texts.joined(separator: "\n") }
        try JSONSerialization.data(withJSONObject: share).write(to: temp.appendingPathComponent("share.json"), options: .atomic)
        let queued = try fm.contentsOfDirectory(at: inbox, includingPropertiesForKeys: nil, options: .skipsHiddenFiles)
        guard queued.count < 8 else { throw CocoaError(.fileWriteOutOfSpace) }
        try fm.moveItem(at: temp, to: inbox.appendingPathComponent(id))
    }
}
