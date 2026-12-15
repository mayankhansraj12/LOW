import AppKit
import LowModels
import LowProtocol
import SwiftUI

// The Agents tab's "Background commands" section (plan-windows-shell 2.3; owner decision
// 8): its rows are `ProcessWords.rows`, drawn by `AgentTreeView` above the turns. This file
// holds the selected command's detail and foot (Stop, Show output, Show in chat, Copy
// command, Open log), the section's foot (Stop all when two or more run), and the keys and
// context menu of its rows. Nothing here asks for a frame: a quiet command sends nothing,
// and the panel's clock turns once a second only while one runs and the panel shows.

enum ProcessesSection {
    /// The row is the section's or one of its commands'.
    static func owns(_ key: String) -> Bool {
        key == ProcessWords.sectionKey || ProcessWords.id(of: key) != nil
    }

    /// A command's first line under its label; `nil` when its title is the command.
    @MainActor static func command(_ model: AgentsModel, _ id: String) -> String? {
        guard let p = model.process(id) else { return nil }
        return ProcessWords.row(p, nowMs: 0).command
    }

    /// S, O, Y, C and L on a selected command: stop it, show its output, copy its command,
    /// show it in chat, open its log; S on the section: stop all when two or more run.
    @MainActor static func letter(_ characters: String, key: String, model: AgentsModel)
        -> Bool
    {
        guard let id = ProcessWords.id(of: key) else {
            guard characters.lowercased() == "s", model.runningProcesses >= 2 else { return false }
            model.stopAllProcesses()
            return true
        }
        guard let p = model.process(id) else { return false }
        switch characters.lowercased() {
        case "s":
            guard p.running else { return false }
            model.stopProcess(id)
        case "o": model.showOutput(id)
        case "y": model.copyCommand(id)
        case "c":
            guard p.cell != nil else { return false }
            model.showProcessInChat(id)
        case "l":
            guard let log = p.log else { return false }
            AgentFiles.open(log)
        default: return false
        }
        return true
    }

    /// A command's context menu: its actions in order, Open log with Reveal and Copy path;
    /// the section's: Stop all when two or more run.
    @MainActor static func menu(_ model: AgentsModel, _ row: AgentTreeRow) -> [MenuEntry] {
        guard let id = row.proc, let p = model.process(id) else {
            return ProcessWords.sectionActions(model.processes).map { a in
                .item(MenuItem(a.label) { model.stopAllProcesses() })
            }
        }
        var out: [MenuEntry] = []
        for action in ProcessWords.actions(p, inChat: p.cell != nil) {
            if action == .openLog, let log = p.log {
                out.append(.separator)
                out += AgentFiles.menu(log)
            } else {
                out.append(.item(MenuItem(action.label) { perform(action, id: id, model) }))
            }
        }
        return out
    }

    /// Carry out one of a command's actions.
    @MainActor static func perform(_ action: ProcessAction, id: String, _ model: AgentsModel) {
        switch action {
        case .stop: model.stopProcess(id)
        case .showOutput: model.showOutput(id)
        case .showInChat: model.showProcessInChat(id)
        case .copyCommand: model.copyCommand(id)
        case .openLog: if let log = model.process(id)?.log { AgentFiles.open(log) }
        case .stopAll: model.stopAllProcesses()
        }
    }
}

/// The selected command's detail, padded 12: its glyph and title, the whole command in
/// `code_small` on `surface`, its facts (Status, Output), and once asked its output's last
/// lines (`session.process_output`), with a line when more came before them.
struct ProcessDetailView: View {
    let model: AgentsModel
    let detail: ProcessDetailWords
    @Environment(\.look) private var look

    /// The line over an output whose start is not shown (`EARLIER_OUTPUT_IN_LOG`).
    static let earlier = "Earlier output is in the log."
    /// The command's accessible name (`PROC_COMMAND`).
    static let commandName = "Command"

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.Space.sp8) {
                AgentGlyphView(glyph: detail.glyph)
                Text(detail.title)
                    .lowFont(.uiStrong, weight: .semibold)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.bottom, Tokens.Space.sp8)
            code(detail.command)
                .accessibilityLabel(Text(ProcessDetailView.commandName))
                .accessibilityValue(Text(detail.command))
            VStack(spacing: 0) {
                ForEach(detail.facts, id: \.label) { fact in
                    HStack(spacing: Tokens.Space.sp12) {
                        Text(fact.label).foregroundStyle(look.color(.textMuted))
                        Spacer(minLength: Tokens.Space.sp8)
                        Text(fact.value).foregroundStyle(look.color(.text)).lineLimit(1)
                    }
                    .lowFont(.small, tabular: true)
                    .frame(height: look.scaled(22))
                    .accessibilityElement(children: .combine)
                }
            }
            .padding(.top, Tokens.Space.sp8)
            if model.shownOutput == detail.id {
                output(model.outputs[detail.id])
            }
        }
        .padding(Tokens.Space.sp12)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func code(_ text: String) -> some View {
        Text(text)
            .lowFont(.codeSmall)
            .foregroundStyle(look.color(.text))
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .padding(Tokens.Space.sp8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                look.color(.surface),
                in: RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous))
    }

    @ViewBuilder private func output(_ o: ProcessOutputText?) -> some View {
        Text(ProcessWordsText.showOutput)
            .lowFont(.micro)
            .foregroundStyle(look.color(.textMuted))
            .padding(.top, Tokens.Space.sp12)
            .padding(.bottom, Tokens.Space.sp4)
            .accessibilityAddTraits(.isHeader)
        if let o, !o.text.isEmpty {
            if o.cut {
                Text(ProcessDetailView.earlier)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.bottom, Tokens.Space.sp4)
            }
            code(o.text)
        } else if let error = o?.error {
            Text(error).lowFont(.small).foregroundStyle(look.color(.textMuted))
        } else if o?.loading == true {
            ProgressView().controlSize(.small)
        } else {
            Text(ProcessWordsText.noOutput)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
        }
    }
}

/// A command's foot, 44 high: Stop (soft, small, at the left) while it runs; at the right
/// Show output, Show in chat, Copy command and Open log (ghost, small; its context menu
/// reveals the file or copies its path).
struct ProcessFoot: View {
    let model: AgentsModel
    let detail: ProcessDetailWords
    @Environment(\.look) private var look

    var body: some View {
        let id = detail.id
        HStack(spacing: Tokens.Space.sp8) {
            if detail.actions.contains(.stop) {
                LowButton(ProcessAction.stop.label, size: .small) { model.stopProcess(id) }
                    .lowHelp(ProcessAction.stop.label + " (S)")
            }
            Spacer(minLength: 0)
            ForEach(detail.actions.filter { $0 != .stop }, id: \.self) { action in
                if action == .openLog, let log = detail.log {
                    LowButton(action.label, variant: .ghost, size: .small) {
                        AgentFiles.open(log)
                    }
                    .lowContextMenu(AgentFiles.menu(log))
                } else {
                    LowButton(action.label, variant: .ghost, size: .small) {
                        ProcessesSection.perform(action, id: id, model)
                    }
                }
            }
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(AgentsPanel.footHeight))
        .overlay(alignment: .top) {
            Rectangle()
                .fill(look.color(.borderSubtle))
                .frame(height: Tokens.Stroke.hairline)
                .accessibilityHidden(true)
        }
    }
}

/// The section's foot while it is selected and two or more run: Stop all.
struct ProcessSectionFoot: View {
    let model: AgentsModel
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowButton(ProcessWordsText.stopAll, size: .small) { model.stopAllProcesses() }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(AgentsPanel.footHeight))
        .overlay(alignment: .top) {
            Rectangle()
                .fill(look.color(.borderSubtle))
                .frame(height: Tokens.Stroke.hairline)
                .accessibilityHidden(true)
        }
    }
}
