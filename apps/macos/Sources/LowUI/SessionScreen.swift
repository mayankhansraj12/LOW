import LowModels
import LowProtocol
import SwiftUI

// Frozen after P0: how a session's panes fit together. Each pane package owns its view;
// this file only places them. Change it through the lead.

/// One session: the transcript, pending approvals, the composer and the status bar, or the
/// terminal view in their place; the inspector on the side.
public struct SessionScreen: View {
    @Bindable var model: SessionModel
    @AppStorage("low.inspector.visible") private var showInspector = false

    public init(model: SessionModel) {
        self.model = model
    }

    public var body: some View {
        Group {
            switch model.viewMode {
            case .rich:
                VStack(spacing: 0) {
                    TranscriptView(model: model.transcript)
                    ApprovalsView(model: model.approvals)
                    ComposerView(model: model.composer)
                    StatusBarView(model: model.status)
                }
            case .terminal:
                TerminalView(model: model.terminal)
            }
        }
        .navigationTitle(model.title ?? "LOW")
        .inspector(isPresented: $showInspector) {
            InspectorView(model: model.inspector)
                .inspectorColumnWidth(min: 240, ideal: 300, max: 480)
        }
        .toolbar {
            ToolbarItem {
                Picker("View", selection: $model.viewMode) {
                    Text("Rich").tag(ViewMode.rich)
                    Text("Terminal").tag(ViewMode.terminal)
                }
                .pickerStyle(.segmented)
                .help("Show the session as the rich view or as the terminal interface")
            }
            ToolbarItem {
                Button {
                    showInspector.toggle()
                } label: {
                    Label("Inspector", systemImage: "sidebar.right")
                }
                .help("Show or hide the inspector")
            }
        }
    }
}
