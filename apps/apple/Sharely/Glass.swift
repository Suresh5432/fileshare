import SwiftUI

/// The website's glass (`apps/web-link/src/styles/tokens.css`): frosted panes over a ribbon
/// in the shape of Sharely's arrow. iOS makes the panes solid by itself for people who ask
/// for less transparency.
extension Color {
    /// For links, symbols and switches.
    static let sharely = adaptive(light: 0x2C46D4, dark: 0xB9C6FF)
    fileprivate static let backdropTop = adaptive(light: 0xE9EDFF, dark: 0x0A0E2A)
    fileprivate static let backdropBottom = adaptive(light: 0xDFE6FF, dark: 0x0C1236)

    fileprivate init(hex: UInt32) {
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

/// `apps/web-link/src/ribbon.svg`, drawn for a screen of any size.
private struct RibbonShape: Shape {
    func path(in rect: CGRect) -> Path {
        func at(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: rect.minX + x / 1440 * rect.width, y: rect.minY + y / 2420 * rect.height)
        }
        var path = Path()
        path.move(to: at(1520, 60))
        path.addCurve(to: at(850, 380), control1: at(1180, 20), control2: at(820, 130))
        path.addCurve(to: at(1400, 780), control1: at(880, 640), control2: at(1500, 420))
        path.addCurve(to: at(60, 1010), control1: at(1320, 1060), control2: at(420, 760))
        path.addCurve(to: at(640, 1440), control1: at(-230, 1230), control2: at(180, 1480))
        path.addCurve(to: at(1390, 1760), control1: at(1130, 1400), control2: at(1560, 1420))
        path.addCurve(to: at(330, 2010), control1: at(1260, 2030), control2: at(700, 1860))
        path.addCurve(to: at(-80, 2400), control1: at(100, 2100), control2: at(20, 2260))
        return path
    }
}

/// What lies behind the glass. Nothing in it moves, so it is drawn once.
struct Ribbon: View {
    var body: some View {
        ZStack {
            LinearGradient(colors: [.backdropTop, .backdropBottom], startPoint: .top, endPoint: .bottom)
            GeometryReader { space in
                let width = space.size.width * 0.12
                ZStack {
                    RibbonShape()
                        .stroke(
                            LinearGradient(
                                colors: ([0x46DCFF, 0x3F7BFF, 0x5A4BFF, 0x2FC6FF, 0x4263FF, 0x7A4DFF] as [UInt32]).map { Color(hex: $0) },
                                startPoint: .topTrailing, endPoint: .bottomLeading
                            ),
                            style: StrokeStyle(lineWidth: width, lineCap: .round)
                        )
                    RibbonShape()
                        .stroke(Color.white.opacity(0.6), style: StrokeStyle(lineWidth: width * 0.18, lineCap: .round))
                        .offset(y: -width * 0.32)
                }
                .blur(radius: 5)
            }
            .opacity(0.5)
        }
        .drawingGroup()
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }
}

/// A form whose rows are panes of glass over the ribbon.
struct GlassForm<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        Form {
            Group { content }
                .listRowBackground(Rectangle().fill(.regularMaterial))
        }
        .scrollContentBackground(.hidden)
        .background(Ribbon())
    }
}

/// The button for a screen's main step.
struct GlassButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline)
            .foregroundStyle(.white)
            .padding(.vertical, 15)
            .padding(.horizontal, 24)
            .background(
                LinearGradient(colors: [Color(hex: 0x506CFA), Color(hex: 0x3B52EE)], startPoint: .top, endPoint: .bottom),
                in: Capsule()
            )
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.spring(response: 0.3, dampingFraction: 0.7), value: configuration.isPressed)
    }
}
