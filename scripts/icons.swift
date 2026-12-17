// Draws Parrot's app icon and menu bar icons. Run from the repository root:
//   swift scripts/icons.swift && bunx tauri icon src-tauri/icons/logo.png
import AppKit

let source = try String(contentsOfFile: "src/components/icons/parrotPath.ts", encoding: .utf8)
let data = source.components(separatedBy: "PARROT_PATH = \"")[1].components(separatedBy: "\"")[0]

/// The parrot's outlines, y up.
let parrot: CGPath = {
    let path = CGMutablePath()
    let scanner = Scanner(string: data)
    func point() -> CGPoint {
        let x = scanner.scanDouble()!, y = scanner.scanDouble()!
        return CGPoint(x: x, y: -y)
    }
    while let command = scanner.scanCharacter() {
        switch command {
        case "M": path.move(to: point())
        case "L": path.addLine(to: point())
        case "Q": let c = point(); path.addQuadCurve(to: point(), control: c)
        case "C": let a = point(), b = point(); path.addCurve(to: point(), control1: a, control2: b)
        case "Z": path.closeSubpath()
        default: fatalError("Unexpected path command \(command)")
        }
    }
    return path
}()

/// Fits the parrot into the middle of `rect`.
func drawParrot(in rect: CGRect) {
    let context = NSGraphicsContext.current!.cgContext
    let box = parrot.boundingBoxOfPath
    let scale = min(rect.width / box.width, rect.height / box.height)
    context.saveGState()
    context.translateBy(x: rect.midX, y: rect.midY)
    context.scaleBy(x: scale, y: scale)
    context.translateBy(x: -box.midX, y: -box.midY)
    context.addPath(parrot)
    context.fillPath(using: .evenOdd)
    context.restoreGState()
}

func write(_ name: String, width: Int, height: Int, draw: () -> Void) throws {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    draw()
    try bitmap.representation(using: .png, properties: [:])!.write(to: URL(filePath: "src-tauri/\(name).png"))
}

/// App icon on Apple's 1024 grid (824 body): one flat colour, a black parrot.
func drawAppIcon(size: CGFloat) {
    let unit = size / 1024
    let body = CGRect(x: 0, y: 0, width: size, height: size).insetBy(dx: 100 * unit, dy: 100 * unit)
    NSColor(srgbRed: 208 / 255, green: 1, blue: 0, alpha: 1).set()
    NSBezierPath(roundedRect: body, xRadius: 185 * unit, yRadius: 185 * unit).fill()
    NSColor.black.set()
    drawParrot(in: body.insetBy(dx: 162 * unit, dy: 162 * unit))
}

enum TrayState { case idle, warning, recording, transcribing }

/// Menu bar icon, 23x18 pt at 4x. Idle is the parrot alone, recording is a solid
/// badge with the parrot cut out, transcribing is an outlined badge with three dots.
func drawTray(_ state: TrayState, color: NSColor) {
    let context = NSGraphicsContext.current!.cgContext
    context.scaleBy(x: 4, y: 4)
    let bounds = CGRect(x: 1, y: 1, width: 21, height: 16)
    let badge = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 4, yRadius: 4)
    color.set()
    badge.lineWidth = 1
    switch state {
    case .idle, .warning:
        drawParrot(in: bounds)
    case .recording:
        badge.stroke()
        badge.fill()
        context.setBlendMode(.destinationOut)
        drawParrot(in: bounds.insetBy(dx: 2, dy: 2))
    case .transcribing:
        badge.stroke()
        for i in -1...1 {
            NSBezierPath(ovalIn: CGRect(x: bounds.midX + CGFloat(i) * 5 - 1.25, y: bounds.midY - 1.25,
                                        width: 2.5, height: 2.5)).fill()
        }
    }
    if state == .warning {
        context.setBlendMode(.destinationOut)
        NSBezierPath(ovalIn: CGRect(x: 15.5, y: 10.5, width: 7.5, height: 7.5)).fill()
        context.setBlendMode(.normal)
        NSColor(srgbRed: 1, green: 0.62, blue: 0.04, alpha: 1).set()
        NSBezierPath(ovalIn: CGRect(x: 16.5, y: 11.5, width: 5.5, height: 5.5)).fill()
    }
}

try write("icons/logo", width: 1024, height: 1024) { drawAppIcon(size: 1024) }

// Light icons for dark menu bars; "_dark" ones for light menu bars.
for (suffix, color) in [("", NSColor.white), ("_dark", NSColor.black)] {
    for (name, state) in [("tray_idle", TrayState.idle), ("tray_idle_warning", .warning),
                          ("tray_recording", .recording), ("tray_transcribing", .transcribing)] {
        try write("resources/\(name)\(suffix)", width: 92, height: 72) { drawTray(state, color: color) }
    }
}

// Linux shows the app icon, with a dot for each busy state.
for (name, dot) in [("say", nil), ("say_warning", NSColor.systemOrange), ("recording", .systemRed),
                    ("transcribing", .systemBlue)] as [(String, NSColor?)] {
    try write("resources/\(name)", width: 64, height: 64) {
        drawAppIcon(size: 64)
        dot?.set()
        if dot != nil { NSBezierPath(ovalIn: CGRect(x: 42, y: 42, width: 20, height: 20)).fill() }
    }
}
