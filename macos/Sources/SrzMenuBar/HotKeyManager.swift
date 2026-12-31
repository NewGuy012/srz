import Carbon
import Foundation

enum HotKeyPreset: String, CaseIterable, Identifiable, Sendable {
    case optionCommandS
    case controlOptionS
    case shiftCommandS

    var id: String { rawValue }

    var displayTitle: String {
        switch self {
        case .optionCommandS: "⌥⌘S"
        case .controlOptionS: "⌃⌥S"
        case .shiftCommandS: "⇧⌘S"
        }
    }

    var modifiers: UInt32 {
        switch self {
        case .optionCommandS: UInt32(optionKey | cmdKey)
        case .controlOptionS: UInt32(controlKey | optionKey)
        case .shiftCommandS: UInt32(shiftKey | cmdKey)
        }
    }
}

private let srzHotKeySignature: OSType = 0x5352_5A21 // "SRZ!"

private func srzHotKeyCallback(
    _ nextHandler: EventHandlerCallRef?,
    _ event: EventRef?,
    _ userData: UnsafeMutableRawPointer?
) -> OSStatus {
    Task { @MainActor in
        HotKeyManager.shared.handleHotKeyPressed()
    }
    return noErr
}

@MainActor
final class HotKeyManager {
    static let shared = HotKeyManager()

    private var hotKeyRef: EventHotKeyRef?
    private var eventHandlerRef: EventHandlerRef?
    private var onTrigger: (() -> Void)?

    private init() {}

    func configure(enabled: Bool, preset: HotKeyPreset, onTrigger: @escaping () -> Void) {
        self.onTrigger = onTrigger
        unregister()
        guard enabled else { return }

        if eventHandlerRef == nil {
            var eventType = EventTypeSpec(
                eventClass: OSType(kEventClassKeyboard),
                eventKind: UInt32(kEventHotKeyPressed)
            )
            InstallEventHandler(
                GetApplicationEventTarget(),
                srzHotKeyCallback,
                1,
                &eventType,
                nil,
                &eventHandlerRef
            )
        }

        let hotKeyID = EventHotKeyID(signature: srzHotKeySignature, id: 1)
        RegisterEventHotKey(
            UInt32(kVK_ANSI_S),
            preset.modifiers,
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &hotKeyRef
        )
    }

    func unregister() {
        if let hotKeyRef {
            UnregisterEventHotKey(hotKeyRef)
            self.hotKeyRef = nil
        }
    }

    func shutdown() {
        unregister()
        if let eventHandlerRef {
            RemoveEventHandler(eventHandlerRef)
            self.eventHandlerRef = nil
        }
        onTrigger = nil
    }

    fileprivate func handleHotKeyPressed() {
        onTrigger?()
    }
}
