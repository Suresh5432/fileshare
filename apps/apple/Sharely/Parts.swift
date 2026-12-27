import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// A white symbol on colour, or a coloured one on a soft patch.
struct Badge: View {
    let symbol: String
    let back: Color
    var ink = Color.white
    var size: CGFloat = 46
    var round = false

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.42, weight: .semibold))
            .foregroundStyle(ink)
            .frame(width: size, height: size)
            .background(back, in: RoundedRectangle(cornerRadius: round ? size / 2 : size * 0.27, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// The page under a screen's title.
struct Page<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(spacing: 14) { content }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
        }
        .background(Color.page.ignoresSafeArea())
    }
}

/// A white card. Rows in it are parted with `Divider`s by `Rows`.
struct Card<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .frame(maxWidth: .infinity)
            .background(Color.card)
            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            .shadow(color: Color(hex: 0x2C46D4).opacity(0.07), radius: 12, y: 4)
    }
}

/// A card with a row for each of `items`; nothing without any.
struct Rows<Item, Row: View>: View {
    private let items: [Item]
    private let row: (Item) -> Row

    init(_ items: [Item], @ViewBuilder row: @escaping (Item) -> Row) {
        self.items = items
        self.row = row
    }

    var body: some View {
        if !items.isEmpty {
            Card {
                ForEach(Array(items.enumerated()), id: \.offset) { at, item in
                    if at > 0 { Divider().padding(.horizontal, 14) }
                    row(item)
                }
            }
        }
    }
}

struct CardRow<Start: View, End: View>: View {
    let title: String
    var detail: String?
    var isError = false
    /// From 0 to 1, while something is on its way.
    var progress: Double?
    @ViewBuilder let start: () -> Start
    @ViewBuilder let end: () -> End

    var body: some View {
        HStack(spacing: 12) {
            start()
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.body.weight(.semibold)).foregroundStyle(Color.primary).lineLimit(1)
                if let progress { ProgressView(value: min(max(progress, 0), 1)).tint(Color.button) }
                if let detail {
                    Text(detail)
                        .font(.footnote)
                        .foregroundStyle(isError ? Color.red : Color.secondary)
                        .lineLimit(isError ? 4 : 2)
                        .multilineTextAlignment(.leading)
                }
            }
            Spacer(minLength: 0)
            end()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .frame(minHeight: 64)
        .contentShape(Rectangle())
    }
}

/// The mark of a row that leads to another screen.
struct Forward: View {
    var body: some View {
        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.secondary).accessibilityHidden(true)
    }
}

struct Heading<End: View>: View {
    let text: String
    @ViewBuilder let end: () -> End

    var body: some View {
        HStack {
            Text(text).font(.headline).accessibilityAddTraits(.isHeader)
            Spacer()
            end().font(.subheadline.weight(.semibold))
        }
        .padding(.horizontal, 6)
        .padding(.top, 6)
    }
}

extension Heading where End == EmptyView {
    init(_ text: String) {
        self.init(text: text) { EmptyView() }
    }
}

/// Quiet words in the middle of a page.
struct Hint: View {
    let text: String
    var isError = false

    init(_ text: String, isError: Bool = false) {
        self.text = text
        self.isError = isError
    }

    var body: some View {
        Text(text)
            .font(.subheadline)
            .foregroundStyle(isError ? Color.red : Color.secondary)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 8)
    }
}

/// Blue figures under a card's picture, for example "Speed 28 MB/s".
struct Figures: View {
    let figures: [(String, String)]

    var body: some View {
        HStack(spacing: 4) {
            ForEach(Array(figures.enumerated()), id: \.offset) { at, figure in
                let (label, value) = figure
                if at > 0 { Rectangle().fill(.white.opacity(0.35)).frame(width: 1, height: 30) }
                VStack(spacing: 2) {
                    Text(label).font(.caption)
                    Text(value).font(.subheadline.bold()).lineLimit(1).minimumScaleFactor(0.7)
                }
                .frame(maxWidth: .infinity)
                .accessibilityElement(children: .combine)
            }
        }
        .foregroundStyle(.white)
        .padding(.vertical, 12)
        .background(Color.button)
    }
}

/// The kind of a file, by its symbol and colour.
enum Kind: String, CaseIterable, Identifiable {
    case images, videos, docs, music, files

    var id: String { rawValue }
    var label: String { rawValue.capitalized }

    var symbol: String {
        switch self {
        case .images: return "photo"
        case .videos: return "play.rectangle.fill"
        case .docs: return "doc.text.fill"
        case .music: return "music.note"
        case .files: return "folder.fill"
        }
    }

    var color: Color {
        switch self {
        case .images: return Color(hex: 0x1F7AE0)
        case .videos: return Color(hex: 0xD6249F)
        case .docs: return Color(hex: 0x17884A)
        case .music: return Color(hex: 0xB86E00)
        case .files: return Color(hex: 0x6D5CF0)
        }
    }

    /// What the file picker offers for it.
    var types: [UTType] {
        switch self {
        case .images: return [.image]
        case .videos: return [.movie]
        case .docs: return [.pdf, .text, .presentation, .spreadsheet, .compositeContent]
        case .music: return [.audio]
        case .files: return [.item]
        }
    }

    static func of(name: String) -> Kind {
        guard let type = UTType(filenameExtension: (name as NSString).pathExtension) else { return .files }
        if type.conforms(to: .image) { return .images }
        if type.conforms(to: .movie) { return .videos }
        if type.conforms(to: .audio) { return .music }
        return Kind.docs.types.contains { type.conforms(to: $0) } ? .docs : .files
    }
}

struct KindBadge: View {
    let kind: Kind
    var size: CGFloat = 46
    var body: some View { Badge(symbol: kind.symbol, back: kind.color, size: size) }
}

extension View {
    /// The screen stays lit while `on`: a phone that sleeps drops its transfer.
    func stayLit(_ on: Bool) -> some View {
        onAppear { UIApplication.shared.isIdleTimerDisabled = on }
            .onChange(of: on) { now in UIApplication.shared.isIdleTimerDisabled = now }
            .onDisappear { UIApplication.shared.isIdleTimerDisabled = false }
    }
}
