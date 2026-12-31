import Carbon
import Foundation

public enum HotKeyPreset: String, CaseIterable, Identifiable, Sendable {
    case optionCommandS
    case controlOptionS
    case shiftCommandS

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .optionCommandS: "⌥⌘S"
        case .controlOptionS: "⌃⌥S"
        case .shiftCommandS: "⇧⌘S"
        }
    }

    var keyCode: UInt32 {
        UInt32(kVK_ANSI_S)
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
public final class HotKeyManager {
    public static let shared = HotKeyManager()

    private var hotKeyRef: EventHotKeyRef?
    private var eventHandlerRef: EventHandlerRef?
    private var onTrigger: (() -> Void)?

    private init() {}

    public func configure(enabled: Bool, preset: HotKeyPreset, onTrigger: @escaping () -> Void) {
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
            preset.keyCode,
            preset.modifiers,
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &hotKeyRef
        )
    }

    public func unregister() {
        if let hotKeyRef {
            UnregisterEventHotKey(hotKeyRef)
            self.hotKeyRef = nil
        }
    }

    public func shutdown() {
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
