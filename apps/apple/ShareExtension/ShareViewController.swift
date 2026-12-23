import UIKit
import UniformTypeIdentifiers

/// Counts across the threads that files arrive on.
private final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    func increment() {
        lock.lock()
        count += 1
        lock.unlock()
    }

    var value: Int {
        lock.lock()
        defer { lock.unlock() }
        return count
    }
}

/// "Sharely" in other apps' share sheets. An extension gets little memory and cannot
/// open the app, so it only puts the files where the app finds them; choosing who gets
/// them, encrypting and sending happen there.
@objc(ShareViewController)
final class ShareViewController: UIViewController {
    private let titleLabel = UILabel()
    private let detailLabel = UILabel()
    private let spinner = UIActivityIndicatorView(style: .medium)
    private let doneButton = UIButton(type: .system)

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        titleLabel.font = .preferredFont(forTextStyle: .headline)
        detailLabel.font = .preferredFont(forTextStyle: .body)
        detailLabel.textColor = .secondaryLabel
        for label in [titleLabel, detailLabel] {
            label.numberOfLines = 0
            label.textAlignment = .center
            label.adjustsFontForContentSizeCategory = true
        }
        doneButton.setTitle("Done", for: .normal)
        doneButton.titleLabel?.font = .preferredFont(forTextStyle: .headline)
        doneButton.addTarget(self, action: #selector(finish), for: .touchUpInside)
        let stack = UIStackView(arrangedSubviews: [spinner, titleLabel, detailLabel, doneButton])
        stack.axis = .vertical
        stack.spacing = 16
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            stack.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
        ])
        titleLabel.text = "Adding to Sharely…"
        doneButton.isHidden = true
        spinner.startAnimating()
        copyFiles()
    }

    private func copyFiles() {
        let items = extensionContext?.inputItems.compactMap { $0 as? NSExtensionItem } ?? []
        let providers = items.flatMap { $0.attachments ?? [] }
        let group = DispatchGroup()
        let added = Counter()
        let count = providers.count
        for provider in providers {
            // The first type is the closest to the original file.
            guard let type = provider.registeredTypeIdentifiers.first(where: {
                UTType($0)?.conforms(to: .data) == true
            }) else { continue }
            group.enter()
            // iOS deletes its copy when this returns, so ours is made inside.
            provider.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                defer { group.leave() }
                guard let url else { return }
                let copied: Void? = try? SharedFolder.add(url, name: Self.name(provider.suggestedName, of: url))
                guard copied != nil else { return }
                added.increment()
            }
        }
        group.notify(queue: .main) { [weak self] in
            Task { @MainActor [weak self] in self?.show(added: added.value, of: count) }
        }
    }

    /// The name the other app gives, which often lacks the ending.
    nonisolated private static func name(_ suggested: String?, of url: URL) -> String {
        guard let suggested, !suggested.isEmpty else { return url.lastPathComponent }
        let ending = url.pathExtension
        if ending.isEmpty || suggested.lowercased().hasSuffix("." + ending.lowercased()) { return suggested }
        return "\(suggested).\(ending)"
    }

    private func show(added: Int, of count: Int) {
        spinner.stopAnimating()
        doneButton.isHidden = false
        if added == 0 {
            titleLabel.text = "Nothing was added"
            detailLabel.text = "Sharely could not read this. Save it to Files, then choose it in Sharely."
        } else {
            titleLabel.text = added == 1 ? "Ready in Sharely" : "\(added) files are ready in Sharely"
            detailLabel.text = "Open Sharely to choose who gets \(added == 1 ? "it" : "them")."
                + (added < count ? " \(count - added) could not be read." : "")
        }
        UIAccessibility.post(notification: .screenChanged, argument: titleLabel)
    }

    @objc private func finish() {
        extensionContext?.completeRequest(returningItems: nil)
    }
}
