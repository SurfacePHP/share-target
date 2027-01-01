import UIKit

final class ShareViewController: UIViewController {
    private let inbox = ShareInbox()
    private var started = false

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !started else { return }
        started = true
        let alert = UIAlertController(title: "Import shared items?", message: nil, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel) { [weak self] _ in
            self?.inbox.cancel(self?.extensionContext)
        })
        alert.addAction(UIAlertAction(title: "Import", style: .default) { [weak self] _ in
            self?.inbox.start(self?.extensionContext)
        })
        present(alert, animated: true)
    }
}
