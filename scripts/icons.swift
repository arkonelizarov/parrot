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

/// Fits the parrot into the middle of `rect`. `eye` draws a bigger eye over the
/// usual one, with the pen at the eye's centre, in the parrot's own units.
func drawParrot(in rect: CGRect, eye: (() -> Void)? = nil) {
    let context = NSGraphicsContext.current!.cgContext
    let box = parrot.boundingBoxOfPath
    let scale = min(rect.width / box.width, rect.height / box.height)
    context.saveGState()
    context.translateBy(x: rect.midX, y: rect.midY)
    context.scaleBy(x: scale, y: scale)
    context.translateBy(x: -box.midX, y: -box.midY)
    context.addPath(parrot)
    context.fillPath(using: .evenOdd)
    if let eye {
        context.translateBy(x: 43.5, y: -40)
        circle(8).fill()
        eye()
    }
    context.restoreGState()
}

func circle(_ radius: CGFloat) -> NSBezierPath {
    NSBezierPath(ovalIn: CGRect(x: -radius, y: -radius, width: 2 * radius, height: 2 * radius))
}

func cutOut(_ path: NSBezierPath) {
    let context = NSGraphicsContext.current!.cgContext
    context.setBlendMode(.destinationOut)
    path.fill()
    context.setBlendMode(.normal)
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

/// Frames of a busy icon, side by side in one picture. tray.rs plays them in a loop.
let frames = 12

/// Menu bar icon, 23x18 pt at 4x. While recording the parrot's eye is a pulsing red
/// light; while transcribing it spins. `phase` goes from 0 to 1 over the loop.
func drawTray(_ state: TrayState, color: NSColor, phase: CGFloat = 0) {
    let context = NSGraphicsContext.current!.cgContext
    let bounds = CGRect(x: 1, y: 1, width: 21, height: 16)
    color.set()
    switch state {
    case .idle, .warning:
        drawParrot(in: bounds)
    case .recording:
        drawParrot(in: bounds) {
            cutOut(circle(12.5))
            NSColor(srgbRed: 1, green: 0.23, blue: 0.19, alpha: 1).set()
            circle(8 + 1.8 * cos(phase * 2 * .pi)).fill()
        }
    case .transcribing:
        drawParrot(in: bounds) {
            cutOut(circle(13))
            let arc = NSBezierPath()
            let start = -360 * phase
            arc.appendArc(withCenter: .zero, radius: 7, startAngle: start, endAngle: start + 250)
            arc.lineWidth = 4.5
            arc.lineCapStyle = .round
            arc.stroke()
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
        let count = state == .recording || state == .transcribing ? frames : 1
        try write("resources/\(name)\(suffix)", width: 92 * count, height: 72) {
            let context = NSGraphicsContext.current!.cgContext
            context.scaleBy(x: 4, y: 4)
            for frame in 0..<count {
                drawTray(state, color: color, phase: CGFloat(frame) / CGFloat(count))
                context.translateBy(x: 23, y: 0)
            }
        }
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
