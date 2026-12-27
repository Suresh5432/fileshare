import SwiftUI

/// The files on their way: from whom to whom, how far, how fast.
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
            if let to = outgoing.to {
                HStack(spacing: 12) {
                    Button { picking = true } label: { Label("Add files", systemImage: "folder") }
                    if case .chat(_, _, let key) = to {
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
            ToolbarItem(placement: .primaryAction) {
                if outgoing.running { Button("Stop") { outgoing.stopAll() } }
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { outgoing.add(urls.map { PickedFile($0) }) }
        }
    }

    private var title: String {
        if outgoing.running { return "Sending" }
        if outgoing.sent == outgoing.files.count { return "Sent" }
        return outgoing.sent == 0 ? "Not sent" : "Partly sent"
    }

    @ViewBuilder
    private func content(_ to: Receiver) -> some View {
        Card {
            HStack {
                person(myself.profile?.avatar, "You")
                Spacer(minLength: 0)
                Way(done: !outgoing.running && outgoing.sent == outgoing.files.count)
                Spacer(minLength: 0)
                person(to.avatar, to.name)
            }
            .padding(.horizontal, 22)
            .padding(.vertical, 20)
            Figures(figures: [("Files", "\(outgoing.sent) of \(outgoing.files.count)"), ("Size", size), ("Speed", speed)])
        }
        Heading(text: "Files") {
            if !outgoing.running && outgoing.sent < outgoing.files.count { Button("Try again") { outgoing.retry() } }
        }
        Rows(outgoing.files) { one in row(one, to) }
        if let code = outgoing.unchecked {
            Card {
                VStack(spacing: 6) {
                    Text("Check who got it").font(.headline)
                    Text("The other device should show the same code:").font(.subheadline)
                    Text(code).bold().textSelection(.enabled)
                }
                .multilineTextAlignment(.center)
                .padding(16)
            }
        } else {
            Label("Only you and \(whom(to)) can open these files", systemImage: "lock.fill")
                .font(.footnote)
                .foregroundStyle(.secondary)
        }
    }

    private func whom(_ to: Receiver) -> String {
        if case .myDevices = to { return "your devices" }
        return to.name
    }

    private var size: String {
        let (done, total) = (outgoing.done, outgoing.total)
        if total == 0 { return "…" }
        return done >= total ? formatBytes(total) : "\(formatBytes(done)) of \(formatBytes(total))"
    }

    private var speed: String {
        if outgoing.files.contains(where: { $0.stage == .sent && $0.note != nil }) { return "–" }
        if !outgoing.running { return "Done" }
        return outgoing.bytesPerSecond > 0 ? "\(formatBytes(outgoing.bytesPerSecond))/s" : "…"
    }

    private func person(_ avatar: UInt16?, _ name: String) -> some View {
        VStack(spacing: 8) {
            Face(avatar: avatar, name: name, size: 68)
            Text(name).font(.subheadline.weight(.semibold)).lineLimit(2).multilineTextAlignment(.center)
        }
        .frame(width: 96)
    }

    private func row(_ one: OutgoingFile, _ to: Receiver) -> some View {
        let moving = one.stage == .sending || one.stage == .waiting
        return CardRow(
            title: one.file.name, detail: said(one, to), isError: one.stage == .failed, progress: moving ? one.fraction : nil
        ) { FilePicture(file: one.file) } end: {
            if moving {
                Button { outgoing.stop(one.id) } label: { Image(systemName: "xmark") }
                    .accessibilityLabel("Do not send \(one.file.name)")
            } else if one.stage == .sent {
                Image(systemName: "checkmark").foregroundStyle(Color.sharely).accessibilityHidden(true)
            }
        }
    }

    private func said(_ one: OutgoingFile, _ to: Receiver) -> String {
        let size = one.file.size.map { " · \(formatBytes($0))" } ?? ""
        switch one.stage {
        case .waiting: return "Waiting\(size)"
        case .sending:
            if one.done > 0 { return "\(formatBytes(one.done))\(one.file.size.map { " of \(formatBytes($0))" } ?? "")" }
            switch to {
            case .direct: return "Waiting for them to accept…"
            case .nearby: return "Connecting…"
            default: return "Getting ready…"
            }
        case .sent: return "\(one.note ?? "Sent")\(size)"
        case .failed: return one.note ?? "Not sent"
        case .stopped: return "Stopped"
        }
    }
}

/// The dotted way from one to the other.
private struct Way: View {
    let done: Bool

    var body: some View {
        VStack(spacing: 4) {
            Path { path in
                path.move(to: CGPoint(x: 2, y: 32))
                path.addQuadCurve(to: CGPoint(x: 78, y: 32), control: CGPoint(x: 40, y: -22))
            }
            .stroke(Color.sharely.opacity(0.6), style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: [4, 5]))
            .frame(width: 80, height: 34)
            Image(systemName: done ? "checkmark" : "arrow.up").font(.title3.bold()).foregroundStyle(Color.sharely)
        }
        .accessibilityHidden(true)
    }
}
