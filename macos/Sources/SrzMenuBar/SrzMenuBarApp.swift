import AppKit
import SwiftUI

@main
@MainActor
enum SrzAppMain {
    private static let delegate = AppDelegate()

    static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.delegate = delegate
        app.run()
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let state = AppState()
    private var statusItem: NSStatusItem!
    private var popover: NSPopover!
    private var readerWindow: NSWindow?
    private var settingsWindow: NSWindow?
    private var contextMenu: NSMenu!

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let button = statusItem.button {
            updateStatusIcon(busy: false)
            button.action = #selector(statusItemClicked(_:))
            button.target = self
            button.sendAction(on: [.leftMouseUp, .rightMouseUp])
        }

        popover = NSPopover()
        popover.contentSize = NSSize(width: PopoverView.popoverWidth, height: 320)
        popover.behavior = .transient
        popover.contentViewController = NSHostingController(rootView: PopoverView(state: state))

        contextMenu = NSMenu()
        contextMenu.addItem(makeMenuItem("Open srz", action: #selector(openPopoverFromMenu)))
        contextMenu.addItem(makeMenuItem("Summarize Clipboard", action: #selector(summarizeClipboardFromMenu)))
        contextMenu.addItem(makeMenuItem("Pop Out Reader Window", action: #selector(openReaderWindow)))
        contextMenu.addItem(makeMenuItem("Open Library Dashboard", action: #selector(openDashboardFromMenu)))
        contextMenu.addItem(.separator())
        contextMenu.addItem(makeMenuItem("Settings…", action: #selector(openSettingsWindow), keyEquivalent: ","))
        contextMenu.addItem(.separator())
        contextMenu.addItem(makeMenuItem("Quit srz", action: #selector(quitApp), keyEquivalent: "q"))

        state.onRequestPopOut = { [weak self] in
            self?.openReaderWindow()
        }
        state.onRequestSettings = { [weak self] in
            self?.openSettingsWindow()
        }
        state.onPreferredHeightChange = { [weak self] height in
            self?.resizePopover(height: height)
        }
        state.onStatusIconChange = { [weak self] busy in
            self?.updateStatusIcon(busy: busy)
        }
        state.onHotKeyChange = { [weak self] enabled, preset in
            HotKeyManager.shared.configure(enabled: enabled, preset: preset) {
                self?.togglePopover(focusInput: true)
            }
        }

        HotKeyManager.shared.configure(enabled: state.hotkeyEnabled, preset: state.hotkeyPreset) { [weak self] in
            self?.togglePopover(focusInput: true)
        }

        state.bootstrap()
    }

    func applicationWillTerminate(_ notification: Notification) {
        HotKeyManager.shared.shutdown()
        state.shutdown()
    }

    private func makeMenuItem(_ title: String, action: Selector, keyEquivalent: String = "") -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: keyEquivalent)
        item.target = self
        return item
    }

    private func updateStatusIcon(busy: Bool) {
        guard let button = statusItem?.button else { return }
        button.image = BrandIcon.menuBarImage(busy: busy)
    }

    private func resizePopover(height: CGFloat) {
        let maxVisible = (statusItem?.button?.window?.screen?.visibleFrame.height ?? 800) - 60
        let clamped = min(max(height, PopoverView.minHeight), min(PopoverView.maxHeight, maxVisible))
        let current = popover.contentSize.height
        guard abs(current - clamped) > 2 else { return }
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.16
            ctx.allowsImplicitAnimation = true
            popover.contentSize = NSSize(width: PopoverView.popoverWidth, height: clamped)
        }
    }

    @objc private func statusItemClicked(_ sender: NSStatusBarButton) {
        guard let event = NSApp.currentEvent else {
            togglePopover(focusInput: true)
            return
        }
        if event.type == .rightMouseUp {
            statusItem.menu = contextMenu
            statusItem.button?.performClick(nil)
            statusItem.menu = nil
        } else {
            togglePopover(focusInput: true)
        }
    }

    @objc private func openPopoverFromMenu() {
        showPopover(focusInput: true)
    }

    @objc private func summarizeClipboardFromMenu() {
        showPopover(focusInput: false)
        state.summarizeClipboard()
    }

    @objc private func openDashboardFromMenu() {
        state.openDashboard()
    }

    @objc private func quitApp() {
        NSApplication.shared.terminate(nil)
    }

    private func togglePopover(focusInput: Bool) {
        if popover.isShown {
            popover.performClose(nil)
        } else {
            showPopover(focusInput: focusInput)
        }
    }

    private func showPopover(focusInput: Bool) {
        guard let button = statusItem.button else { return }
        NSApp.activate(ignoringOtherApps: true)
        if !popover.isShown {
            popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        }
        if focusInput {
            state.inputFocusToken += 1
        }
    }

    @objc private func openReaderWindow() {
        popover.performClose(nil)
        if readerWindow == nil {
            let hosting = NSHostingController(rootView: ReaderWindowView(state: state))
            let window = NSWindow(contentViewController: hosting)
            window.title = "srz Reader"
            window.setContentSize(NSSize(width: 720, height: 760))
            window.minSize = NSSize(width: 540, height: 520)
            window.styleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
            window.titlebarAppearsTransparent = true
            window.toolbarStyle = .unified
            window.isReleasedWhenClosed = false
            window.center()
            readerWindow = window
        }
        NSApp.activate(ignoringOtherApps: true)
        readerWindow?.makeKeyAndOrderFront(nil)
    }

    @objc private func openSettingsWindow() {
        popover.performClose(nil)
        if settingsWindow == nil {
            let hosting = NSHostingController(rootView: SettingsWindowView(state: state))
            let window = NSWindow(contentViewController: hosting)
            window.title = "srz Settings"
            window.setContentSize(NSSize(width: 480, height: 470))
            window.styleMask = [.titled, .closable, .miniaturizable]
            window.toolbarStyle = .unified
            window.isReleasedWhenClosed = false
            window.center()
            settingsWindow = window
        }
        NSApp.activate(ignoringOtherApps: true)
        settingsWindow?.makeKeyAndOrderFront(nil)
    }
}
