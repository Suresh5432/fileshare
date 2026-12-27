import SwiftUI

/// The app's colours and shapes: white cards on a pale page, as on Android (`Theme.kt`).
extension Color {
    /// For links, symbols and switches.
    static let sharely = adaptive(light: 0x2C46D4, dark: 0xB9C6FF)
    /// What lies behind the cards.
    static let page = adaptive(light: 0xF4F6FF, dark: 0x0B0F26)
    static let card = adaptive(light: 0xFFFFFF, dark: 0x181D3D)
    /// Behind quiet buttons, empty bars and pictures that are not there yet.
    static let quiet = adaptive(light: 0xE4E9FF, dark: 0x283063)
    /// Where white letters stand on it.
    static let button = Color(hex: 0x3B52EE)

    init(hex: UInt32) {
        self.init(uiColor: UIColor(hex: hex))
    }

    private static func adaptive(light: UInt32, dark: UInt32) -> Color {
        Color(uiColor: UIColor { UIColor(hex: $0.userInterfaceStyle == .dark ? dark : light) })
    }
}

private extension UIColor {
    convenience init(hex: UInt32) {
        self.init(
            red: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }
}

/// A form whose rows are cards on the page.
struct CardForm<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        Form {
            Group { content }.listRowBackground(Color.card)
        }
        .scrollContentBackground(.hidden)
        .background(Color.page.ignoresSafeArea())
    }
}

/// The big buttons at the foot of a screen.
struct BigButtonStyle: ButtonStyle {
    enum Look { case send, receive, quiet }

    var look = Look.send
    @Environment(\.isEnabled) private var enabled

    private var colors: [Color] {
        switch look {
        case .send: return [Color(hex: 0x506CFA), Color(hex: 0x3B52EE)]
        case .receive: return [Color(hex: 0x178A4C), Color(hex: 0x0F7A41)]
        case .quiet: return [.quiet, .quiet]
        }
    }

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline)
            .foregroundStyle(look == .quiet ? Color.sharely : Color.white)
            .frame(maxWidth: .infinity, minHeight: 56)
            .background(
                LinearGradient(colors: colors, startPoint: .top, endPoint: .bottom),
                in: RoundedRectangle(cornerRadius: 18, style: .continuous)
            )
            .opacity(enabled ? 1 : 0.45)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.spring(response: 0.3, dampingFraction: 0.7), value: configuration.isPressed)
    }
}

/// A small round-ended button at the end of a row or the top of a screen.
struct PillStyle: ButtonStyle {
    var strong = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.semibold))
            .lineLimit(1)
            .foregroundStyle(strong ? Color.white : Color.sharely)
            .padding(.horizontal, 15)
            .frame(minHeight: 38)
            .background(strong ? Color.button : Color.quiet, in: Capsule())
            .opacity(enabled ? (configuration.isPressed ? 0.7 : 1) : 0.5)
    }
}
