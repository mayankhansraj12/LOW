import LowModels
import LowProtocol
import SwiftUI

/// The model picker (5.17, plan-frontier 5.4): an icon for where the model runs and its
/// name without the provider. It opens a popover with a filter field over every model to
/// choose (`models.list`): the recent ones first, then the rest in the host's order. Each
/// row has the place icon, the name, a state or fit chip and the host's hint ("$4 / $20",
/// "Plan", "Local · 118 tok/s"); a local model in a session with turns says what moving to
/// it costs ("Re-reads 18K tokens · about 2.5 min"), and with files in the chat what it
/// does with them ("Sends this chat's 3 files to OpenAI"). "Manage models" ends it.
/// Choosing one moves the session to it.
struct ModelPicker: View {
    let model: ComposerModel
    @State private var isOpen = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    static func icon(_ place: ModelPlace) -> Icon {
        switch place {
        case .computer: .chip
        case .cloud: .cloud
        case .server: .server
        }
    }

    static let manage = "Manage models"
    /// The filter field's placeholder.
    static let filter = "Filter models"
    /// The popover's width (`layout.picker_w`).
    static let width = Tokens.Layout.pickerW
    /// Rows shown before the list scrolls.
    static let rows = 8

    /// The menu of `sections`, then a separator and "Manage models": the same models as
    /// the popover, by heading, for the menu bar's Session › Model.
    static func menu(
        _ sections: [ComposerModelSection], choose: @escaping @MainActor (String) -> Void,
        manage: @escaping @MainActor () -> Void
    ) -> [MenuEntry] {
        var entries: [MenuEntry] = []
        for section in sections {
            entries.append(.head(section.title))
            for item in section.items {
                entries.append(
                    .item(
                        MenuItem(
                            item.name, detail: item.price, isCurrent: item.isCurrent,
                            trailing: item.state.map { .value($0) }, id: item.model
                        ) { choose(item.model) }))
            }
        }
        if !entries.isEmpty { entries.append(.separator) }
        return entries + [.item(MenuItem(ModelPicker.manage, id: "manage") { manage() })]
    }

    var body: some View {
        let name = ModelPlace.name(model.model)
        Button {
            isOpen = true
        } label: {
            Interactive(isSelected: isOpen) { state in
                CappedWidth(LowPicker.width) {
                    HStack(spacing: Tokens.Space.sp4) {
                        LowIcon(ModelPicker.icon(model.place), size: .small)
                            .foregroundStyle(
                                look.color(state.isEnabled ? .textMuted : .textDisabled))
                        Text(name)
                            .lowFont(.small, weight: .medium)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        LowIcon(.chevronDown, size: .mini)
                            .foregroundStyle(
                                look.color(state.isEnabled ? .textMuted : .textDisabled))
                    }
                    .padding(.leading, Tokens.Space.sp8)
                    .padding(.trailing, Tokens.Space.sp6)
                    .frame(height: look.size.control)
                }
                .paint(
                    LowPicker.appearance(.inline, tone: .normal, state: state),
                    corner: Tokens.Radius.sm
                )
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .onKeyPress(keys: [.return, .downArrow]) { _ in
            isOpen = true
            return .handled
        }
        .onChange(of: model.modelPickerRequest) {
            if isEnabled { isOpen = true }
        }
        .popover(isPresented: $isOpen, arrowEdge: .top) {
            ModelPickerPanel(model: model) { isOpen = false }
                .look(look)
        }
        .help(name)
        .accessibility(LowPicker.descriptor(name: A11y.model, value: name, isEnabled: isEnabled))
    }
}

/// The picker's popover: the filter field, the rows, "Manage models". Up and Down move the
/// current row, Enter chooses it, Esc closes.
struct ModelPickerPanel: View {
    let model: ComposerModel
    let close: () -> Void
    @State private var filter = ""
    @State private var current: String?
    @FocusState private var fieldFocused: Bool
    @Environment(\.look) private var look

    var body: some View {
        let rows = model.pickerRows(filter: filter)
        let prices = model.modelPrices
        let selected = current.flatMap { id in rows.first { $0.id == id }?.id } ?? rows.first?.id
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            TextField(ModelPicker.filter, text: $filter)
                .textFieldStyle(.plain)
                .lowFont(.ui)
                .focused($fieldFocused)
                .padding(.horizontal, Tokens.Space.sp8)
                .frame(height: look.size.input)
                .background(
                    RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                        .fill(look.color(.control))
                )
                .onKeyPress(.downArrow) {
                    move(rows, by: 1, from: selected)
                    return .handled
                }
                .onKeyPress(.upArrow) {
                    move(rows, by: -1, from: selected)
                    return .handled
                }
                .onSubmit {
                    if let selected { choose(selected) }
                }
                .accessibility(A11yDescriptor(.textField, ModelPicker.filter, value: filter))
            if rows.isEmpty {
                Text("No models match")
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.horizontal, Tokens.Space.sp8)
                    .frame(height: look.size.row, alignment: .leading)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(spacing: 0) {
                            ForEach(rows) { row in
                                ModelPickerRow(
                                    row: row,
                                    // With files in the chat, what choosing it does with
                                    // them comes first (plan-attachments 7.10).
                                    price: model.pickerFileLines[row.id] ?? prices[row.id],
                                    isCurrent: row.id == model.model,
                                    isSelected: row.id == selected
                                ) { choose(row.id) }
                                .id(row.id)
                            }
                        }
                    }
                    .frame(maxHeight: CGFloat(ModelPicker.rows) * look.scaled(44))
                    .onChange(of: selected) { _, id in
                        if let id { proxy.scrollTo(id) }
                    }
                }
            }
            Divider()
            Button(ModelPicker.manage) {
                close()
                model.manageModels()
            }
            .buttonStyle(.plain)
            .lowFont(.small)
            .foregroundStyle(look.color(.text))
            .padding(.horizontal, Tokens.Space.sp8)
            .frame(height: look.size.row)
        }
        .padding(Tokens.Space.sp6)
        .frame(width: ModelPicker.width)
        .onAppear { fieldFocused = true }
        .task { await model.loadPickerLines(for: model.pickerRows().map(\.id)) }
    }

    private func move(_ rows: [PickerRow], by step: Int, from selected: String?) {
        guard !rows.isEmpty else { return }
        let i = rows.firstIndex { $0.id == selected } ?? 0
        current = rows[(i + step + rows.count) % rows.count].id
    }

    private func choose(_ id: String) {
        close()
        model.chooseModel(id)
    }
}

/// One model of the picker: the place icon, the name, its chip, and its hint or price under
/// it; a check on the session's own model.
struct ModelPickerRow: View {
    let row: PickerRow
    let price: String?
    let isCurrent: Bool
    let isSelected: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive(isSelected: isSelected) { state in
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(ModelPicker.icon(row.place), size: .small)
                        .foregroundStyle(look.color(.textMuted))
                    VStack(alignment: .leading, spacing: 0) {
                        Text(row.name)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.text))
                            .lineLimit(1)
                        if let second = price ?? row.hint {
                            Text(second)
                                .lowFont(.small)
                                .foregroundStyle(look.color(.textMuted))
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: Tokens.Space.sp4)
                    if let chip = row.chip {
                        Text(chip).lowFont(.small).foregroundStyle(look.color(.textMuted))
                    }
                    if isCurrent {
                        LowIcon(.check, size: .small).foregroundStyle(look.color(.accent))
                    }
                }
                .padding(.horizontal, Tokens.Space.sp8)
                .frame(minHeight: look.size.row)
                .padding(.vertical, Tokens.Space.sp2)
                .contentShape(Rectangle())
                .background {
                    if isSelected || state.isHovered {
                        RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                            .fill(look.layer(isSelected ? .selected : .hover))
                    }
                }
            }
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .help(row.id)
        .accessibility(
            A11yDescriptor(
                .button, row.name,
                value: [row.chip, row.hint].compactMap { $0 }.joined(separator: ", "),
                state: isCurrent ? .selected : []))
    }
}
