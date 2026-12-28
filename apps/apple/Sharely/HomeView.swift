import SwiftUI

/// The first screen: what to send, what went before, and the two big buttons.
struct HomeView: View {
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var outgoing = Outgoing.shared
    @ObservedObject private var chats = Chats.shared
    @State private var recent: [TransferRecord] = []
    @State private var contacts: [ContactInfo] = []
    @ObservedObject private var met = Met.shared
    @State private var picked: RecentPerson?

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Logo(size: 34)
                Text("Sharely").font(.title2.bold()).accessibilityAddTraits(.isHeader)
                Spacer()
                BellButton()
                ScanButton()
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
            Page {
                categories
                if outgoing.running, let to = outgoing.to { onItsWay(to) }
                let people = RecentPerson.among(recent, chats.list?.chats ?? [], contacts, met.people)
                if !people.isEmpty {
                    Heading("Recent people")
                    RecentPeople(people: people) { picked = $0 }
                }
                Heading(text: "Recent files") {
                    if !recent.isEmpty { NavigationLink("See all", value: Place.history) }
                }
                if recent.isEmpty {
                    Card { Hint("What you send and receive shows here.").padding(.vertical, 26) }
                } else {
                    Rows(Array(recent.prefix(3))) { transfer in
                        NavigationLink(value: Place.history) { TransferRow(transfer: transfer) }.buttonStyle(.plain)
                    }
                }
                Heading("More ways to share")
                Card {
                    NavigationLink(value: Place.connection) {
                        CardRow(title: "Connect with others", detail: "Phones and computers send to each other") {
                            Badge(symbol: "person.2", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38))
                        } end: { Forward() }
                    }
                    .buttonStyle(.plain)
                    Divider().padding(.horizontal, 14)
                    NavigationLink(value: Place.links) {
                        CardRow(title: "Share with a link", detail: "For anyone, no app needed") {
                            Badge(symbol: "link", back: Color(hex: 0xE4E9FF), ink: Color(hex: 0x3347DD))
                        } end: { Forward() }
                    }
                    .buttonStyle(.plain)
                }
                if let space = Self.space {
                    Card {
                        CardRow(title: "Phone storage", detail: space) {
                            Badge(symbol: "iphone", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38))
                        } end: { EmptyView() }
                    }
                }
            }
            HStack(spacing: 12) {
                Button { nav.select(.images) } label: { Label("Send", systemImage: "paperplane.fill") }
                    .buttonStyle(BigButtonStyle(look: .send))
                Button { nav.over = .receive } label: { Label("Receive", systemImage: "tray.and.arrow.down.fill") }
                    .buttonStyle(BigButtonStyle(look: .receive))
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
        }
        .background(Color.page.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .sheet(item: $picked) { one in PersonSheet(person: one).presentationDetents([.medium, .large]) }
        .onAppear { Task { await load() } }
        .task(id: "\(chats.changes) \(outgoing.running) \(nav.over == nil)") { await load() }
    }

    private var categories: some View {
        Card {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 3), spacing: 16) {
                ForEach([Kind.images, .videos, .docs, .music]) { kind in
                    Button { nav.select(kind) } label: { category(kind.label, kind.symbol, kind.color) }
                }
                NavigationLink(value: Place.notes) { category("Notes", "square.and.pencil", Color(hex: 0xD63A31)) }
                Button { nav.select(.files) } label: { category(Kind.files.label, Kind.files.symbol, Kind.files.color) }
            }
            .buttonStyle(.plain)
            .padding(.vertical, 18)
        }
    }

    private func category(_ label: String, _ symbol: String, _ color: Color) -> some View {
        VStack(spacing: 7) {
            Badge(symbol: symbol, back: color, size: 56, round: true)
            Text(label).font(.subheadline.weight(.semibold))
        }
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
    }

    private func onItsWay(_ to: Receiver) -> some View {
        Card {
            Button { nav.send(at: .sending) } label: {
                CardRow(
                    title: "Sending to \(namesOf(outgoing.people.map(\.name)))", detail: "\(outgoing.sent) of \(outgoing.files.count) files",
                    progress: outgoing.total == 0 ? 0 : Double(outgoing.done) / Double(outgoing.total)
                ) { Face(avatar: to.avatar, name: to.name) } end: { Forward() }
            }
            .buttonStyle(.plain)
        }
    }

    private func load() async {
        if let some = try? await Sharely.shared.call({ try $0.transferHistory(limit: 200) }) { recent = some }
        if let some = try? await Sharely.shared.call({ try $0.listContacts() }) { contacts = some }
        // Who the devices are that are no contacts: their accounts' names, if they have any.
        await met.look(recent.filter { $0.succeeded && $0.peerName == nil }.map(\.peerDeviceId))
    }

    private static var space: String? {
        let home = URL(fileURLWithPath: NSHomeDirectory())
        guard let facts = try? home.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeTotalCapacityKey]),
              let free = facts.volumeAvailableCapacityForImportantUsage, let all = facts.volumeTotalCapacity else { return nil }
        return "\(formatBytes(UInt64(max(0, free)))) free of \(formatBytes(UInt64(max(0, all))))"
    }
}

/// The website's mark (`apps/web-link/src/logo.svg`).
struct Logo: View {
    let size: CGFloat

    var body: some View {
        LogoLine()
            .stroke(.white, style: StrokeStyle(lineWidth: size * 5.5 / 64, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
            .background(LinearGradient(
                stops: [
                    .init(color: Color(hex: 0x40D9FF), location: 0), .init(color: Color(hex: 0x4263FF), location: 0.42),
                    .init(color: Color(hex: 0x7A4DFF), location: 1),
                ],
                startPoint: .topLeading, endPoint: .bottomTrailing
            ))
            .clipShape(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous))
            .accessibilityHidden(true)
    }
}

private struct LogoLine: Shape {
    func path(in rect: CGRect) -> Path {
        let unit = rect.width / 64
        func at(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x * unit, y: y * unit) }
        var path = Path()
        path.move(to: at(46, 18))
        path.addLine(to: at(25, 18))
        // Half circles: down the left side, then down the right one.
        path.addArc(center: at(25, 25), radius: 7 * unit, startAngle: .degrees(-90), endAngle: .degrees(90), clockwise: true)
        path.addLine(to: at(39, 32))
        path.addArc(center: at(39, 39), radius: 7 * unit, startAngle: .degrees(-90), endAngle: .degrees(90), clockwise: false)
        path.addLine(to: at(18, 46))
        path.move(to: at(41, 11))
        path.addLine(to: at(48, 18))
        path.addLine(to: at(41, 25))
        path.move(to: at(23, 39))
        path.addLine(to: at(16, 46))
        path.addLine(to: at(23, 53))
        return path
    }
}
