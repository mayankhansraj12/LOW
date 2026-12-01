import LowModels
import LowProtocol
import SwiftUI

/// The terminal view (ui-spec 6.2): LOW's terminal program, drawn by the host, in place of
/// the chat area. The sidebar, the header and the inspector stay as they are.
///
/// It fills the area on `background`, the grid 8 in from each side, sized to what fits
/// (`TermGeometry.fit`): the first size opens the terminal view, later ones resize it, and
/// leaving the screen closes it. Below 20 x 5 cells the area says to make the window
/// larger. The grid takes the focus when it appears, on a click and on F6 to this pane.
public struct TerminalView: View {
    let model: TerminalModel
    let showRich: (@MainActor () -> Void)?
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap
    @Environment(WindowModel.self) private var window: WindowModel?
    @State private var focused = false
    @State private var dropTarget = false
    @State private var focusSerial = 0

    /// `showRich`: the context menu's "Switch to the rich view".
    public init(model: TerminalModel, showRich: (@MainActor () -> Void)? = nil) {
        self.model = model
        self.showRich = showRich
    }

    public var body: some View {
        let metrics = TermMetrics.of(look)
        let palette = TermPalette(look)
        GeometryReader { proxy in
            let fit = TermGeometry.fit(
                width: proxy.size.width, height: proxy.size.height,
                cellWidth: metrics.cellWidth, cellHeight: metrics.cellHeight)
            Group {
                if fit.fits {
                    ZStack(alignment: .topLeading) {
                        TerminalGridView(
                            model: model, metrics: metrics, palette: palette, focused: focused
                        )
                        .padding(TermGeometry.inset)
                        TerminalInputLayer(
                            model: model, metrics: metrics, keymap: keymap,
                            focusSerial: focusSerial, onFocus: { focused = $0 },
                            onDropTarget: { dropTarget = $0 }, showRich: showRich)
                    }
                } else {
                    EmptyState(TermGeometry.tooSmall)
                }
            }
            .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
            .onChange(of: fit, initial: true) { _, size in
                // No launch animation with reduced motion (the system's, the app's).
                model.still = look.motion == .reduced
                model.fit(size)
            }
        }
        .background(look.color(.background))
        .overlay {
            if dropTarget {
                // 7.4: a 2 pt dashed `accent` outline 4 inside the target's edge.
                Rectangle()
                    .strokeBorder(
                        look.color(.accent), style: StrokeStyle(lineWidth: 2, dash: [6, 4])
                    )
                    .padding(4)
                    .allowsHitTesting(false)
            }
        }
        .clipped()
        .onDisappear { model.leave() }
        .onChange(of: window?.focusRequest?.serial) {
            if window?.focusRequest?.pane == .transcript { focusSerial += 1 }
        }
    }
}
