import SwiftUI

/// A secret field (ui-spec 5.6), for API keys: the value is drawn as dots in a
/// `SecureField`, and an `eye` icon button shows it while it is pressed on. The value is
/// never logged, never placed in a tooltip or an accessibility value, and cannot be copied
/// while hidden. Enter runs `onSubmit`; Esc restores the value it had when focus arrived.
public struct SecretField: View {
    let label: String
    @Binding var text: String
    let placeholder: String
    let help: String?
    let error: String?
    let onSubmit: () -> Void
    @State private var shown = false
    @State private var isHovered = false
    @State private var valueAtFocus = ""
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    public init(
        _ label: String, text: Binding<String>, placeholder: String = "", help: String? = nil,
        error: String? = nil, onSubmit: @escaping () -> Void = {}
    ) {
        self.label = label
        self._text = text
        self.placeholder = placeholder
        self.help = help
        self.error = error
        self.onSubmit = onSubmit
    }

    /// Role and name: a text field whose value is never exposed.
    public nonisolated static func descriptor(_ label: String) -> A11yDescriptor {
        FieldLook.descriptor(label, value: "", isSecret: true)
    }

    /// The name of the eye button, as the mockups title it: what pressing it does.
    public nonisolated static func eyeName(shown: Bool) -> String {
        shown ? "Hide key" : "Show key"
    }

    public var body: some View {
        let state = ControlState(
            isHovered: isEnabled && (isHovered || forced.contains(.hover)),
            isFocused: isEnabled && (isFocused || forced.contains(.focused)),
            isEnabled: isEnabled, isError: error != nil)
        FieldFrame(label: label, help: help, error: error) {
            FieldBox(size: .regular, state: state) {
                HStack(spacing: Tokens.Space.sp6) {
                    Group {
                        if shown {
                            TextField("", text: $text)
                        } else {
                            SecureField("", text: $text)
                        }
                    }
                    .textFieldStyle(.plain)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
                    .tint(look.color(.accent))
                    .focused($isFocused)
                    .focusEffectDisabled()
                    .background(alignment: .leading) {
                        if text.isEmpty {
                            Text(placeholder)
                                .lowFont(.ui)
                                .lineLimit(1)
                                .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                    .onSubmit(onSubmit)
                    .onChange(of: isFocused) { _, focused in
                        if focused { valueAtFocus = text }
                    }
                    .onExitCommand { text = valueAtFocus }
                    .accessibility(SecretField.descriptor(label))
                    IconButton(
                        shown ? .eyeOff : .eye, name: SecretField.eyeName(shown: shown),
                        isOn: $shown, size: .small
                    )
                    .padding(.trailing, FieldLook.trailingButtonOffset)
                }
            }
            .onHover { isHovered = $0 }
        }
    }
}
