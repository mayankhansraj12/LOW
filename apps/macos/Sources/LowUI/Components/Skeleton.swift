import SwiftUI

/// A skeleton (ui-spec 5.16): a still placeholder for content on its way. Rectangles with
/// radius `r.xs` filled with the `hover` layer, shaped like the lines they stand for: 12
/// high, 60 %, 85 % and 40 % of the width, one to a line of body text. No shimmer. It
/// appears only once loading has taken 150 ms; in low-memory mode the word "Loading"
/// replaces it.
public struct Skeleton: View {
    let lines: Int
    let delayed: Bool
    @State private var shown = false
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - lines: the lines it stands for.
    ///   - delayed: wait 150 ms before appearing; false where the wait already happened.
    public init(lines: Int = 3, delayed: Bool = true) {
        self.lines = lines
        self.delayed = delayed
    }

    /// The widths of the lines, in turn, as fractions of the width.
    public nonisolated static let widths: [CGFloat] = [0.6, 0.85, 0.4]

    /// How long loading takes before a skeleton appears.
    public nonisolated static let delay: Duration = .milliseconds(150)

    /// The word shown in low-memory mode.
    public nonisolated static let word = "Loading"

    /// Role and name: a status, "Loading".
    public nonisolated static let descriptor = A11yDescriptor(.status, word)

    public var body: some View {
        Group {
            if look.lowMemory {
                Text(Skeleton.word).lowFont(.small).foregroundStyle(look.color(.textMuted))
            } else {
                GeometryReader { proxy in
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(0..<lines, id: \.self) { i in
                            RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
                                .fill(look.layer(.hover))
                                .frame(
                                    width: (proxy.size.width
                                        * Skeleton.widths[i % Skeleton.widths.count]).rounded(),
                                    height: 12
                                )
                                .frame(height: look.size.bodyLine)
                        }
                    }
                }
                .frame(height: look.size.bodyLine * CGFloat(lines))
            }
        }
        .opacity(shown || !delayed ? 1 : 0)
        .task {
            guard delayed else { return }
            try? await Task.sleep(for: Skeleton.delay)
            shown = true
        }
        .accessibility(Skeleton.descriptor, grouping: .combine)
    }
}
