import SwiftUI
import UIKit

/// Links anyone can open in a browser; the key is only in the link.
struct LinksView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var picking = false
    @State private var picked: URL?
    @State private var expiresDays = ""
    @State private var maxDownloads = ""
    @State private var created: String?
    @State private var links: [ShareLinkInfo] = []
    @State private var deleting: ShareLinkInfo?
    @State private var openUrl = ""
    @State private var opened: URL?
    /// The link whose code is shown.
    @State private var coded: Data?

    var body: some View {
        CardForm {
            Section("Make a link") {
                Button { picking = true } label: {
                    CardRow(title: picked?.lastPathComponent ?? "Choose a file", detail: "Anyone with the link can open it, no app needed") {
                        if let picked { KindBadge(kind: Kind.of(name: picked.lastPathComponent)) } else { Badge(symbol: "plus", back: .button) }
                    } end: { Forward() }
                }
                .disabled(state.busy)
                .listRowInsets(EdgeInsets())
                TextField("Days to keep (plan maximum)", text: $expiresDays).keyboardType(.numberPad)
                TextField("Max downloads (unlimited)", text: $maxDownloads).keyboardType(.numberPad)
                ActionButton("Create link", state: state) { create() }.disabled(state.busy || picked == nil)
                if let created {
                    Text("Your link is ready").bold()
                    QrImage(text: created)
                    Text(created).font(.caption.monospaced()).textSelection(.enabled)
                    Button("Copy link") { UIPasteboard.general.string = created }
                    ShareLink(item: created)
                    Button("Done") { self.created = nil }
                }
            }
            Section {
                Button("Refresh") { refresh() }.disabled(state.busy)
                if links.isEmpty { Text("No links yet.").font(.footnote) }
                ForEach(links, id: \.linkId) { link in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(link.name ?? formatBytes(link.sizeBytes))
                            Text("Downloads \(link.downloadCount)/\(link.maxDownloads.map(String.init) ?? "unlimited") · until \(String(link.expiresAt.prefix(10)))")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        if let url = link.url {
                            Button { UIPasteboard.general.string = url } label: { Image(systemName: "doc.on.doc") }.accessibilityLabel("Copy")
                            ShareLink(item: url) { Image(systemName: "square.and.arrow.up") }.accessibilityLabel("Share")
                            Button { coded = coded == link.linkId ? nil : link.linkId } label: { Image(systemName: "qrcode") }
                                .accessibilityLabel(coded == link.linkId ? "Hide QR code" : "Show QR code")
                        }
                        Button("Delete", role: .destructive) { deleting = link }.disabled(state.busy)
                    }
                    // Otherwise a tap on the row would press them all.
                    .buttonStyle(.borderless)
                    // Swipe left to delete; the list closes the gap when it goes.
                    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                        Button(role: .destructive) { deleting = link } label: {
                            Label("Delete", systemImage: "trash")
                        }
                        .disabled(state.busy)
                    }
                    if coded == link.linkId, let url = link.url { QrImage(text: url) }
                }
            } header: {
                Text("My links")
            } footer: {
                Text("A link can be shared again only from the device that made it.")
            }
            Section("Open a link") {
                TextField("Sharely link", text: $openUrl)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)
                ActionButton("Download", state: state) { open() }.disabled(state.busy || openUrl.isEmpty)
                if let opened {
                    ShareLink(item: opened) { Label("Open or share \(opened.lastPathComponent)", systemImage: "square.and.arrow.up") }
                }
            }
            Section { StatusLine(state: state) }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { picked = url }
        }
        .task {
            let nav = Navigator.shared
            if let file = nav.linkFile { picked = file }
            if let link = nav.scannedLink { openUrl = link }
            (nav.linkFile, nav.scannedLink) = (nil, nil)
            if sharely.serverUrl != nil { refresh() }
        }
        .confirmationDialog(
            "Delete this link?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                guard let link = deleting else { return }
                state.perform("Deleting…") {
                    try await sharely.call { try $0.deleteShareLink(linkId: link.linkId) }
                    withAnimation(.easeInOut(duration: 0.3)) {
                        links.removeAll { $0.linkId == link.linkId }
                    }
                    return "Link deleted."
                }
            }
        } message: {
            Text("Anyone who has it will no longer be able to download the file.")
        }
    }

    private func refresh() {
        state.perform("Loading links…") {
            links = try await sharely.call { try $0.listShareLinks() }
            return nil
        }
    }

    private func create() {
        guard let url = picked else { return }
        let days = UInt32(expiresDays)
        let downloads = UInt32(maxDownloads)
        let work = FileManager.default.temporaryDirectory.appendingPathComponent("link-work").path
        state.perform("Encrypting and uploading…") {
            let link = try await sharely.call { client -> ShareLinkInfo in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                return try client.createShareLink(
                    sourcePath: source.path,
                    chunkSize: chunkSize,
                    expiresDays: days,
                    maxDownloads: downloads,
                    workDirectory: work
                )
            }
            created = link.url
            picked = nil
            SharedFiles.shared.sent(url)
            links = try await sharely.call { try $0.listShareLinks() }
            return "Link ready. Anyone with it can download the file until it expires."
        }
    }

    private func open() {
        let url = openUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        let directory = Sharely.directory("received").path
        state.perform("Downloading and decrypting…") {
            let link = try await sharely.call { try $0.openShareLink(url: url, outputDirectory: directory) }
            opened = URL(fileURLWithPath: link.path)
            openUrl = ""
            let saved = Sharely.showInFiles(link.path)
            return "\(link.fileName) (\(formatBytes(link.sizeBytes))) is \(saved ? "saved in the Files app, in the folder Sharely" : "in the app, under Files")."
        }
    }
}
