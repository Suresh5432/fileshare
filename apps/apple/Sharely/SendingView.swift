import SwiftUI

/// The files on their way: from whom to whom, how far, how fast. More people can be
/// asked in.
struct SendingView: View {
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var outgoing = Outgoing.shared
    @ObservedObject private var myself = Myself.shared
    @State private var picking = false

    var body: some View {
        VStack(spacing: 0) {
            Page {
                if let to = outgoing.to { content(to) } else { Hint("Choose files on the Home screen.") }
            }
            if !outgoing.files.isEmpty {
                HStack(spacing: 12) {
                    Button { picking = true } label: { Label("Add files", systemImage: "folder") }
                    if outgoing.people.count == 1, case .chat(_, _, let key)? = outgoing.people.first {
                        Button { nav.openChat(key) } label: { Label("Chat", systemImage: "bubble.left") }
                    }
                }
                .buttonStyle(BigButtonStyle(look: .quiet))
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
            }
        }
        .background(Color.page.ignoresSafeArea())
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden()
        .stayLit(outgoing.running)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Close") { nav.over = nil } }
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                if outgoing.running { Button("Stop") { outgoing.stopAll() } }
                if !outgoing.files.isEmpty {
                    Button { nav.steps.append(.invite) } label: { Label("Invite", systemImage: "plus").labelStyle(.titleAndIcon) }
                        .buttonStyle(PillStyle(strong: true))
                }
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { outgoing.add(urls.map { PickedFile($0) }) }
        }
    }

    private var title: String {
        if outgoing.running {
            guard let to = outgoing.to else { return "Sending" }
            switch to {
            case .nearby, .direct, .room:
                let moved = outgoing.files.contains { $0.to.id == to.id && ($0.done > 0 || $0.stage == .sent) }
                return moved ? "Connected" : "Connecting…"
            default: return "Sending"
            }
        }
        if allSent { return "Sent" }
        return outgoing.sent == 0 ? "Not sent" : "Partly sent"
    }

    private var allSent: Bool { outgoing.sent == outgoing.files.count }

    @ViewBuilder
    private func content(_ to: Receiver) -> some View {
        let people = outgoing.people
        ConnectedCard(
            from: [Party(name: "You", avatar: myself.profile?.avatar)],
            to: people.map { Party(name: $0.name, avatar: $0.avatar) },
            moving: outgoing.running && !outgoing.paused,
            symbol: !outgoing.running && allSent ? "checkmark" : "square.and.arrow.up",
            status: status(to, people.count),
            items: "\(outgoing.sent) of \(outgoing.files.count)", size: size, speed: speed
        ) {
            if !outgoing.running && !allSent { Button("Try again") { outgoing.retry() }.buttonStyle(PillStyle(strong: true)) }
        }
        Heading(text: "Details") { Button("View all") { nav.steps.append(.history) } }
        ForEach(people, id: \.id) { one in part(one) }
        // Nobody can vouch for a device that is not known.
        if !people.contains(where: \.isStranger) {
            Label("Only you and \(whom(people)) can open these files", systemImage: "lock.fill")
                .font(.footnote)
                .foregroundStyle(.secondary)
        }
    }

    private func status(_ to: Receiver, _ people: Int) -> String {
        if outgoing.paused { return "Paused" }
        if outgoing.running { return people > 1 ? "Sending to \(to.name)" : "Sending files" }
        if allSent { return outgoing.files.count == 1 ? "File sent" : "Files sent" }
        return "\(outgoing.files.count - outgoing.sent) not sent"
    }

    private func whom(_ people: [Receiver]) -> String {
        if people.count > 1 { return "the people you chose" }
        if case .myDevices? = people.first { return "your devices" }
        return people.first?.name ?? ""
    }

    private var size: String {
        let (done, total) = (outgoing.done, outgoing.total)
        if total == 0 { return "…" }
        return done >= total ? formatBytes(total) : "\(formatBytes(done)) / \(formatBytes(total))"
    }

    private var speed: String {
        if outgoing.files.contains(where: { $0.stage == .sent && $0.note != nil }) { return "–" }
        if !outgoing.running { return allSent ? "Done" : "–" }
        if outgoing.paused { return "–" }
        return outgoing.bytesPerSecond > 0 ? "\(formatBytes(outgoing.bytesPerSecond))/s" : "…"
    }

    /// What one of the receivers gets.
    private func part(_ to: Receiver) -> some View {
        let files = outgoing.files.filter { $0.to.id == to.id }
        return Card {
            PartyLine(party: Party(name: to.name, avatar: to.avatar), at: files.first?.at ?? Date(), title: "To \(to.name)")
            ForEach(files) { one in
                Divider().padding(.horizontal, 14)
                row(one)
            }
        }
    }

    private func row(_ one: OutgoingFile) -> some View {
        let going = one.stage == .sending || one.stage == .waiting
        let moving = one.stage == .sending && one.done > 0
        return FileRow(
            name: one.file.name, strong: moving ? formatBytes(one.done) : nil, detail: said(one),
            isError: one.stage == .failed, progress: going ? one.fraction : nil
        ) { FilePicture(file: one.file, size: 60) } end: {
            if going {
                // What the phone uploads in the background goes by itself.
                if moving {
                    Button { outgoing.pause(!outgoing.paused) } label: { Image(systemName: outgoing.paused ? "play.fill" : "pause.fill") }
                        .accessibilityLabel("\(outgoing.paused ? "Go on with" : "Pause") \(one.file.name)")
                }
                Button { outgoing.stop(one.id) } label: { Image(systemName: "xmark") }
                    .accessibilityLabel("Do not send \(one.file.name)")
            } else if one.stage == .sent {
                Image(systemName: "checkmark").foregroundStyle(Color.sharely).accessibilityHidden(true)
            }
        }
    }

    private func said(_ one: OutgoingFile) -> String {
        let size = one.file.size.map { " · \(formatBytes($0))" } ?? ""
        switch one.stage {
        case .waiting: return "Waiting\(size)"
        case .sending:
            if one.done > 0 { return (one.file.size.map { " / \(formatBytes($0))" } ?? "") + (outgoing.paused ? " · Paused" : "") }
            switch one.to {
            case .direct: return "Waiting for them to accept…"
            case .nearby: return "Connecting…"
            case .room(_, _, _, let known): return known ? "Connecting…" : "Waiting for them to accept…"
            default: return "Getting ready…"
            }
        case .sent: return "\(one.note ?? "Sent")\(size)"
        case .failed: return one.note ?? "Not sent"
        case .stopped: return "Stopped"
        }
    }
}
