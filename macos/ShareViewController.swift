import AppKit

final class ShareViewController: NSViewController {
    private let inbox = ShareInbox()

    override func loadView() {
        let row = NSStackView(views: [
            NSButton(title: "Cancel", target: self, action: #selector(cancelImport)),
            NSButton(title: "Import shared items", target: self, action: #selector(startImport))
        ])
        row.edgeInsets = NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
        view = row
        preferredContentSize = row.fittingSize
    }
    @objc private func cancelImport() {
        inbox.cancel(extensionContext)
    }
    @objc private func startImport(_ sender: NSButton) {
        sender.isEnabled = false
        inbox.start(extensionContext)
    }
}
