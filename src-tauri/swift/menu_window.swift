import AppKit
import SwiftUI

// The window under the menu bar icon. Parrot's Rust side sends what it shows as
// JSON (`MenuWindow` in menu_window.rs) and hears back which button was pressed.

private struct MenuState: Decodable, Equatable {
    struct Recent: Decodable, Equatable, Identifiable {
        let id: Int64
        let line: String
    }

    var title = ""
    /// On the right of the title, unless there is something to cancel.
    var hint = ""
    var busy = false
    var notices: [String] = []
    var update: String?
    var recent: [Recent] = []
    var claudeAccess = false
    /// Whether to say that Claude has to be connected.
    var claudeToConnect = false
    var autoLaunch = false
    /// Why the last click at the bottom did nothing.
    var note: String?
    var autoUpdate = false
    /// Every text that doesn't depend on the state, by name.
    var strings: [String: String] = [:]
}

@MainActor private final class MenuModel: ObservableObject {
    @Published var state = MenuState()
    @Published var copied: Int64?
    // What is under the pointer. Here and not in the view, whose @State needs a
    // compiler plugin that only comes with the full Xcode.
    @Published var hovered: FooterItem?
    /// Clicked, so its tip is gone until the pointer comes back.
    @Published var hushed: FooterItem?
    @Published var row: Int64?
    /// Returns whether it worked.
    var act: (String) -> Bool = { _ in false }
    var resized: (CGSize) -> Void = { _ in }

    func text(_ name: String) -> String { state.strings[name] ?? "" }

    func copy(_ id: Int64) {
        guard act("copy:\(id)") else { return }
        copied = id
        AccessibilityNotification.Announcement(text("copied")).post()
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if copied == id { copied = nil }
        }
    }
}

private enum FooterItem { case open, claude, launch, update, quit }

/// Claude access, Auto-launch, Auto-update and Quit are the same in every Superdone app.
/// Drawn by Lucide, lucide.dev, ISC License (resources/Lucide-LICENSE.txt).
private enum FooterIcon: String {
    case claudeOn = #"<path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/><path d="M2 14h2"/><path d="M20 14h2"/><path d="M15 13v2"/><path d="M9 13v2"/>"#
    case claudeOff = #"<path d="M13.67 8H18a2 2 0 0 1 2 2v4.33"/><path d="M2 14h2"/><path d="M20 14h2"/><path d="M22 22 2 2"/><path d="M8 8H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h12a2 2 0 0 0 1.414-.586"/><path d="M9 13v2"/><path d="M9.67 4H12v2.33"/>"#
    case launchOn = #"<path d="M9 9.003a1 1 0 0 1 1.517-.859l4.997 2.997a1 1 0 0 1 0 1.718l-4.997 2.997A1 1 0 0 1 9 14.996z"/><circle cx="12" cy="12" r="10"/>"#
    case launchOff = #"<path d="m2 2 20 20"/><path d="M8.35 2.69A10 10 0 0 1 21.3 15.65"/><path d="M19.08 19.08A10 10 0 1 1 4.92 4.92"/>"#
    case updateOn = #"<path d="m17 15-5.5 5.5L9 18"/><path d="M5 17.743A7 7 0 1 1 15.71 10h1.79a4.5 4.5 0 0 1 1.5 8.742"/>"#
    case updateOff = #"<path d="m2 2 20 20"/><path d="M5.782 5.782A7 7 0 0 0 9 19h8.5a4.5 4.5 0 0 0 1.307-.193"/><path d="M21.532 16.5A4.5 4.5 0 0 0 17.5 10h-1.79A7.008 7.008 0 0 0 10 5.07"/>"#
    case quit = #"<path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/>"#
    case open = #"<path d="M21 4h-7"/><path d="M10 4H3"/><path d="M21 12h-9"/><path d="M8 12H3"/><path d="M21 20h-5"/><path d="M12 20H3"/><path d="M14 2v4"/><path d="M8 10v4"/><path d="M16 18v4"/>"#

    /// A template, so it takes the color of the text around it.
    @MainActor var image: Image {
        let svg = #"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"# + rawValue + "</svg>"
        let image = NSImage(data: Data(svg.utf8)) ?? NSImage()
        image.isTemplate = true
        return Image(nsImage: image)
    }
}

private struct MenuView: View {
    @ObservedObject var model: MenuModel
    private var state: MenuState { model.state }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            header
            ForEach(state.notices, id: \.self) { notice in
                line(notice, symbol: "exclamationmark.triangle.fill", button: model.text("details"), action: "open")
            }
            if let update = state.update {
                line(update, symbol: "arrow.down.circle.fill",
                     button: model.text("update"), action: "update")
            }
            if state.recent.isEmpty {
                Text(model.text("empty")).font(.callout).foregroundStyle(.secondary)
            } else {
                rows
            }
            if let note = state.note {
                Text(note).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if state.claudeToConnect { connectClaude }
            footer
        }
        .padding(14)
        .frame(width: 290)
        .fixedSize()
        .onGeometryChange(for: CGSize.self) { $0.size } action: { model.resized($0) }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(state.title).font(.headline).lineLimit(1)
            Spacer(minLength: 8)
            if state.busy {
                link(model.text("cancel")) { _ = model.act("cancel") }
            } else {
                Text(state.hint).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }

    private func link(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(title).contentShape(Rectangle().inset(by: -6)) }
            .buttonStyle(.plain)
            .font(.caption)
            .foregroundStyle(Color.accentColor)
            .fixedSize()
    }

    private func line(_ text: String, symbol: String, button: String, action: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).frame(width: 16).foregroundStyle(.secondary).accessibilityHidden(true)
            Text(text).font(.caption).lineLimit(1)
            Spacer(minLength: 8)
            link(button) { _ = model.act(action) }
        }
    }

    /// The last dictations. A click copies one.
    private var rows: some View {
        VStack(spacing: 2) {
            ForEach(state.recent) { recent in
                let isMarked = model.row == recent.id
                Button { model.copy(recent.id) } label: {
                    HStack(spacing: 8) {
                        Text(recent.line).lineLimit(1).truncationMode(.tail)
                        Spacer(minLength: 0)
                        if isMarked || model.copied == recent.id {
                            Text(model.text(model.copied == recent.id ? "copied" : "copy"))
                                .font(.caption).foregroundStyle(.secondary).fixedSize()
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .background(isMarked ? Color.primary.opacity(0.06) : .clear, in: RoundedRectangle(cornerRadius: 8))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(recent.line)
                .accessibilityHint(model.text("copy"))
                .onHover { inside in
                    if inside { model.row = recent.id } else if model.row == recent.id { model.row = nil }
                }
            }
        }
        .padding(.horizontal, -8)
    }

    /// What is left to do after turning on Claude access. The window grows for it.
    private var connectClaude: some View {
        HStack(spacing: 8) {
            Text(model.text("connectClaude")).font(.callout)
            Spacer(minLength: 0)
            Button(model.text("showHow")) { _ = model.act("show-how") }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .accessibilityHint(model.text("showHowHint"))
        }
        .padding(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 6))
        .background(Color.accentColor.opacity(0.10), in: RoundedRectangle(cornerRadius: 9))
    }

    private var footer: some View {
        HStack(spacing: 14) {
            button(.open, .open, name: model.text("settings")) { _ = model.act("open") }
                .padding(.horizontal, -5)
            Spacer().overlay(alignment: .trailing) { if !isLongTip { tip } }
            // 16 points between the icons: each has 5 more on every side to click.
            HStack(spacing: 6) {
                button(.claude, state.claudeAccess ? .claudeOn : .claudeOff, name: model.text("claudeAccess"), isOn: state.claudeAccess) {
                    // The strip that comes with it would be under the tip.
                    model.hushed = .claude
                    _ = model.act("claude-access")
                }
                button(.launch, state.autoLaunch ? .launchOn : .launchOff, name: model.text("autoLaunch"), isOn: state.autoLaunch) {
                    _ = model.act("auto-launch")
                }
                button(.update, state.autoUpdate ? .updateOn : .updateOff, name: model.text("autoUpdate"), isOn: state.autoUpdate) {
                    _ = model.act("auto-update")
                }
                button(.quit, .quit, name: model.text("quit")) { _ = model.act("quit") }
            }
            .padding(.horizontal, -5)
        }
        .overlay(alignment: .top) {
            if isLongTip { Color.clear.frame(height: 0).overlay(alignment: .bottomTrailing) { tip } }
        }
        // The space to click around the icons takes no room in the window.
        .padding(.vertical, -6.5)
    }

    private func button(_ item: FooterItem, _ icon: FooterIcon, name: String, isOn: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            icon.image.frame(width: 28, height: 28).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(isOn ? Color.accentColor : .primary.opacity(model.hovered == item ? 1 : 0.68))
        .onHover { inside in
            if inside { model.hovered = item } else if model.hovered == item { model.hovered = nil }
            if !inside, model.hushed == item { model.hushed = nil }
        }
        .accessibilityLabel(name)
        .accessibilityValue(item == .open || item == .quit ? "" : tipText(item))
    }

    /// What fits in no two lines next to the icons goes above them.
    private var isLongTip: Bool { model.hovered.map { tipText($0).count > 30 } ?? false }

    /// Shown at once, unlike the system tooltip, which waits. It uses the free space next to the icons, so it covers nothing.
    @ViewBuilder private var tip: some View {
        if let item = model.hovered, item != model.hushed {
            let text = tipText(item)
            let width: CGFloat? = text.count > 60 ? 220 : isLongTip ? nil : text.count > 16 ? 80 : nil
            // The build number stays with its version.
            Text(text.replacingOccurrences(of: " (", with: "\u{A0}("))
                .font(.caption)
                .fixedSize(horizontal: width == nil, vertical: true)
                .frame(width: width, alignment: .leading)
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(.primary.opacity(0.12)))
                .shadow(color: .black.opacity(0.18), radius: 4, y: 1)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }

    private func tipText(_ item: FooterItem) -> String {
        switch item {
        case .open: model.text("openTip")
        case .claude: model.text(state.claudeAccess ? "claudeAccessOn" : "claudeAccessOff")
        case .launch: model.text(state.autoLaunch ? "autoLaunchOn" : "autoLaunchOff")
        case .update: model.text(state.autoUpdate ? "autoUpdateOn" : "autoUpdateOff")
        case .quit: model.text("quit")
        }
    }
}

/// Takes the keyboard without making Parrot the app in front.
private final class MenuPanel: NSPanel {
    var act: (String) -> Void = { _ in }
    var dismiss: () -> Void = {}

    override var canBecomeKey: Bool { true }
    override func cancelOperation(_ sender: Any?) { dismiss() }

    /// By the key and not the letter, which differs in a Russian layout.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.capsLock) == .command else {
            return super.performKeyEquivalent(with: event)
        }
        switch event.keyCode {
        case 12: act("quit")  // Q
        case 13: dismiss()  // W
        case 43: act("open")  // ,
        default: return super.performKeyEquivalent(with: event)
        }
        return true
    }
}

@MainActor private final class MenuWindow: NSObject, NSWindowDelegate {
    static let shared = MenuWindow()
    private static let radius: CGFloat = 14

    let model = MenuModel()
    var callback: (@convention(c) (UnsafePointer<CChar>) -> Bool)?
    private weak var button: NSStatusBarButton?
    private var panel: MenuPanel?
    private var content: NSView?
    private var outside: Any?

    private func send(_ action: String) -> Bool {
        guard let callback else { return false }
        return action.withCString { callback($0) }
    }

    /// The icon to open under. macOS makes a new one each time it is shown again.
    func attach(_ button: NSStatusBarButton) {
        self.button = button
        // Clicks reach a view on top of the button. This is for VoiceOver, which presses the button itself.
        button.target = self
        button.action = #selector(toggle)
        button.setAccessibilityLabel("Parrot")
    }

    @objc func toggle() {
        if panel?.isVisible == true { close() } else { open() }
    }

    var isOpen: Bool { panel?.isVisible == true }

    func highlight() {
        if isOpen { button?.highlight(true) }
    }

    private func open() {
        guard button?.window != nil else { return }
        let panel = panel ?? makePanel()
        self.panel = panel
        model.copied = nil
        model.hovered = nil
        model.hushed = nil
        model.row = nil
        place(content?.fittingSize ?? .zero)
        panel.makeKeyAndOrderFront(nil)
        button?.highlight(true)
        outside = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] _ in
            MainActor.assumeIsolated { self?.closeUnlessOnIcon() }
        }
        _ = send("opened")
    }

    func close() {
        guard let panel, panel.isVisible else { return }
        if let outside { NSEvent.removeMonitor(outside) }
        outside = nil
        panel.orderOut(nil)
        button?.highlight(false)
        _ = send("closed")
    }

    /// A click on the icon closes the window by itself. Closing it here first would make that click open it again.
    private func closeUnlessOnIcon() {
        if let frame = button?.window?.frame, frame.contains(NSEvent.mouseLocation), NSEvent.pressedMouseButtons != 0 { return }
        close()
    }

    nonisolated func windowDidResignKey(_ notification: Notification) {
        MainActor.assumeIsolated { closeUnlessOnIcon() }
    }

    private func makePanel() -> MenuPanel {
        let panel = MenuPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        panel.isReleasedWhenClosed = false
        panel.level = .popUpMenu
        panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .transient, .ignoresCycle]
        panel.hidesOnDeactivate = false
        panel.animationBehavior = .utilityWindow
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.title = "Parrot"
        panel.delegate = self
        panel.dismiss = { [weak self] in self?.close() }
        panel.act = { [weak self] in _ = self?.model.act($0) }

        let box = MenuBackground()
        box.boxType = .custom
        box.titlePosition = .noTitle
        box.contentViewMargins = .zero
        box.cornerRadius = Self.radius
        box.borderWidth = 0.5
        box.fillColor = .windowBackgroundColor
        box.borderColor = .separatorColor
        let host = NSHostingView(rootView: MenuView(model: model))
        host.sizingOptions = [.intrinsicContentSize]
        host.translatesAutoresizingMaskIntoConstraints = false
        panel.contentView = box
        box.addSubview(host)
        content = host
        NSLayoutConstraint.activate([
            host.topAnchor.constraint(equalTo: box.topAnchor),
            host.leadingAnchor.constraint(equalTo: box.leadingAnchor),
        ])
        model.resized = { [weak self] size in
            // Not while SwiftUI is still laying the window out.
            DispatchQueue.main.async { if self?.panel?.isVisible == true { self?.place(size) } }
        }
        return panel
    }

    /// Under the icon, and inside the screen. The top edge stays where it is when the height changes.
    private func place(_ size: CGSize) {
        guard let panel, let icon = button?.window, size.width > 0, size.height > 0 else { return }
        let screen = (icon.screen ?? NSScreen.main)?.visibleFrame ?? icon.frame
        let x = max(min(icon.frame.minX, screen.maxX - size.width - 8), screen.minX + 8)
        let y = icon.frame.minY - 4 - size.height
        let frame = NSRect(x: x, y: y, width: size.width, height: size.height)
        if panel.frame != frame {
            panel.setFrame(frame, display: true)
            panel.invalidateShadow()
        }
    }

    func start(_ callback: @escaping @convention(c) (UnsafePointer<CChar>) -> Bool) {
        self.callback = callback
        model.act = { [weak self] action in
            guard let self else { return false }
            // First, so that what comes next isn't under this window.
            if action == "open" { self.close() }
            return self.send(action)
        }
    }
}

private final class MenuBackground: NSBox {
    override var isFlipped: Bool { true }
    /// The first click acts, whichever app is in front.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

// All of these must be called on the main thread.

@_cdecl("parrot_menu_start")
public func parrotMenuStart(_ callback: @escaping @convention(c) (UnsafePointer<CChar>) -> Bool) {
    MainActor.assumeIsolated { MenuWindow.shared.start(callback) }
}

@_cdecl("parrot_menu_attach")
public func parrotMenuAttach(_ button: UnsafeMutableRawPointer) {
    let button = Unmanaged<NSStatusBarButton>.fromOpaque(button).takeUnretainedValue()
    MainActor.assumeIsolated { MenuWindow.shared.attach(button) }
}

/// Returns false if the JSON isn't what `MenuState` expects.
@_cdecl("parrot_menu_show_state")
public func parrotMenuShowState(_ json: UnsafePointer<CChar>) -> Bool {
    guard let state = try? JSONDecoder().decode(MenuState.self, from: Data(String(cString: json).utf8)) else { return false }
    MainActor.assumeIsolated {
        let model = MenuWindow.shared.model
        guard model.state != state else { return }
        if let note = state.note, note != model.state.note { AccessibilityNotification.Announcement(note).post() }
        if state.claudeToConnect, !model.state.claudeToConnect, MenuWindow.shared.isOpen {
            AccessibilityNotification.Announcement(model.text("connectClaude")).post()
        }
        model.state = state
    }
    return true
}

@_cdecl("parrot_menu_toggle")
public func parrotMenuToggle() { MainActor.assumeIsolated { MenuWindow.shared.toggle() } }

/// The menu bar drops the highlight when the mouse button goes up.
@_cdecl("parrot_menu_highlight")
public func parrotMenuHighlight() { MainActor.assumeIsolated { MenuWindow.shared.highlight() } }

@_cdecl("parrot_menu_close")
public func parrotMenuClose() { MainActor.assumeIsolated { MenuWindow.shared.close() } }
