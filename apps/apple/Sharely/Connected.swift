import SwiftUI

/// Someone at one end of a transfer.
struct Party {
    let name: String
    var avatar: UInt16?
}

/// "Ann", "Ann and Ben", "Ann and 3 others".
func namesOf(_ names: [String]) -> String {
    switch names.count {
    case 0: return ""
    case 1: return names[0]
    case 2: return "\(names[0]) and \(names[1])"
    default: return "\(names[0]) and \(names.count - 1) others"
    }
}

/// Two ends and the files flying between them, with what is known of the transfer below.
struct ConnectedCard<Extra: View>: View {
    let from: [Party]
    let to: [Party]
    /// Files are flying now.
    let moving: Bool
    let symbol: String
    let status: String
    let items: String
    let size: String
    let speed: String
    @ViewBuilder let extra: () -> Extra

    var body: some View {
        Card {
            HStack(alignment: .top, spacing: 4) {
                Side(people: from)
                Way(moving: moving).frame(maxWidth: .infinity).frame(height: 72)
                Side(people: to)
            }
            .padding(.horizontal, 12)
            .padding(.top, 22)
            VStack(spacing: 12) {
                Image(systemName: symbol).font(.title2.weight(.semibold)).foregroundStyle(Color.sharely).accessibilityHidden(true)
                Text(status).font(.headline).multilineTextAlignment(.center)
                extra()
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
            Figures(figures: [("Items", items), ("Size", size), ("Speed", speed)])
        }
    }
}

/// One face, or the first few of many.
private struct Side: View {
    let people: [Party]

    var body: some View {
        let some = Array(people.prefix(3))
        VStack(spacing: 6) {
            HStack(spacing: some.count == 1 ? 0 : -20) {
                ForEach(Array(some.enumerated()), id: \.offset) { _, one in
                    Face(avatar: one.avatar, name: one.name, size: some.count == 1 ? 68 : 48)
                        .padding(2)
                        .background(Color.card, in: Circle())
                }
            }
            .frame(height: 72)
            Text(people.count == 1 ? people[0].name : "\(people.count) people").font(.subheadline.weight(.semibold)).lineLimit(2).multilineTextAlignment(.center)
        }
        .frame(width: 104)
    }
}

/// The dashed way from one to the other, with files on it while they fly.
private struct Way: View {
    let moving: Bool
    @Environment(\.accessibilityReduceMotion) private var still
    private static let tiles = [Kind.images.color, Kind.videos.color, Kind.docs.color]

    var body: some View {
        TimelineView(.animation(minimumInterval: nil, paused: !moving || still)) { time in
            Canvas { context, size in
                var path = Path()
                path.move(to: CGPoint(x: 0, y: size.height * 0.55))
                path.addQuadCurve(
                    to: CGPoint(x: size.width, y: size.height * 0.55), control: CGPoint(x: size.width / 2, y: -size.height * 0.25)
                )
                context.stroke(
                    path, with: .color(Color.sharely.opacity(0.55)), style: StrokeStyle(lineWidth: 1.5, lineCap: .round, dash: [4, 5])
                )
                guard moving else { return }
                let turn = 2.6
                let flight = still ? 0.2 : time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: turn) / turn
                for (at, color) in Self.tiles.enumerated() {
                    tile(context, size, (flight + Double(at) / 3).truncatingRemainder(dividingBy: 1), color)
                }
            }
        }
        .accessibilityHidden(true)
    }

    /// A small file at `part` of the way, faint near both ends.
    private func tile(_ context: GraphicsContext, _ size: CGSize, _ part: Double, _ color: Color) {
        let rest = 1 - part
        let (width, height) = (Double(size.width), Double(size.height))
        let x: Double = part * width
        let ends: Double = (rest * rest + part * part) * 0.55
        let y: Double = (ends - rest * part * 0.5) * height
        var seen = context
        seen.opacity = min(1, min(part, rest) * 6)
        let sheet = CGRect(x: x - 7, y: y - 8.5, width: 14, height: 17)
        seen.fill(Path(roundedRect: sheet, cornerRadius: 4), with: .color(color))
        for row in 1...2 {
            let line = CGRect(x: sheet.minX + 3.5, y: sheet.minY + sheet.height * CGFloat(row) / 3 - 0.75, width: 7, height: 1.5)
            seen.fill(Path(roundedRect: line, cornerRadius: 0.75), with: .color(.white))
        }
    }
}

/// Whose files follow, and since when; it stands at the right.
struct PartyLine: View {
    let party: Party
    let at: Date
    var title: String?

    var body: some View {
        HStack(spacing: 10) {
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 2) {
                Text(title ?? party.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                Text(when).font(.caption).foregroundStyle(.secondary)
            }
            Face(avatar: party.avatar, name: party.name, size: 38)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }

    private var when: String {
        let format = DateFormatter()
        format.dateStyle = .medium
        format.timeStyle = .short
        format.doesRelativeDateFormatting = true
        return format.string(from: at)
    }
}

/// A file with its picture and how far it is; `strong` is the part of the words in blue.
struct FileRow<Picture: View, End: View>: View {
    let name: String
    var strong: String?
    let detail: String
    var isError = false
    var progress: Double?
    @ViewBuilder let picture: () -> Picture
    @ViewBuilder let end: () -> End

    var body: some View {
        HStack(spacing: 12) {
            picture()
            VStack(alignment: .leading, spacing: 6) {
                Text(name).font(.subheadline.weight(.semibold)).lineLimit(1)
                if let progress { ProgressView(value: min(max(progress, 0), 1)).tint(Color.button) }
                (Text(strong ?? "").bold().foregroundColor(.sharely) + Text(detail).foregroundColor(isError ? .red : .secondary))
                    .font(.footnote)
                    .lineLimit(isError ? 4 : 2)
            }
            Spacer(minLength: 0)
            end()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }
}
