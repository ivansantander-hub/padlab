// Draws the app icon (1024×1024 PNG) with CoreGraphics: a violet→cyan tile with a white
// gamepad and a pulse line. Run: swift scripts/make-icon.swift assets/icon/icon.png
import AppKit

let size: CGFloat = 1024
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon.png"
let space = CGColorSpaceCreateDeviceRGB()
guard let ctx = CGContext(data: nil, width: Int(size), height: Int(size), bitsPerComponent: 8, bytesPerRow: 0,
                          space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { exit(1) }
func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor { CGColor(red: r / 255, green: g / 255, blue: b / 255, alpha: a) }

// Tile on the macOS icon grid (824 pt, centered), with a soft drop shadow.
let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
let tilePath = CGPath(roundedRect: tile, cornerWidth: 185, cornerHeight: 185, transform: nil)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -14), blur: 36, color: rgb(0, 0, 0, 0.35))
ctx.addPath(tilePath); ctx.setFillColor(rgb(20, 24, 33)); ctx.fillPath()
ctx.restoreGState()
ctx.saveGState()
ctx.addPath(tilePath); ctx.clip()
let gradient = CGGradient(colorsSpace: space, colors: [rgb(118, 86, 255), rgb(92, 120, 255), rgb(40, 200, 236)] as CFArray, locations: [0, 0.55, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 100, y: 924), end: CGPoint(x: 924, y: 100), options: [])
// Top sheen.
let sheen = CGGradient(colorsSpace: space, colors: [rgb(255, 255, 255, 0.22), rgb(255, 255, 255, 0)] as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(sheen, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 560), options: [])
ctx.restoreGState()

// Gamepad silhouette (y grows upward in CoreGraphics).
let white = rgb(255, 255, 255)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 24, color: rgb(20, 10, 60, 0.35))
ctx.setFillColor(white)
let body = CGMutablePath()
body.addPath(CGPath(roundedRect: CGRect(x: 232, y: 430, width: 560, height: 230), cornerWidth: 115, cornerHeight: 115, transform: nil))
body.addEllipse(in: CGRect(x: 214, y: 300, width: 250, height: 250))
body.addEllipse(in: CGRect(x: 560, y: 300, width: 250, height: 250))
body.addPath(CGPath(roundedRect: CGRect(x: 330, y: 400, width: 364, height: 180), cornerWidth: 60, cornerHeight: 60, transform: nil))
ctx.addPath(body); ctx.fillPath()
ctx.restoreGState()

// Controls cut into the body in the tile's violet.
let ink = rgb(104, 92, 255)
ctx.setFillColor(ink)
ctx.fillEllipse(in: CGRect(x: 300, y: 470, width: 120, height: 120))       // left stick
ctx.setFillColor(white)
ctx.fillEllipse(in: CGRect(x: 330, y: 500, width: 60, height: 60))
ctx.setFillColor(ink)
for (dx, dy) in [(0.0, 44.0), (44.0, 0.0), (-44.0, 0.0), (0.0, -44.0)] {    // face buttons
    ctx.fillEllipse(in: CGRect(x: 652 + dx - 24, y: 530 + dy - 24, width: 48, height: 48))
}
// Pulse line across the middle: the "diagnostic" mark.
ctx.setStrokeColor(rgb(40, 200, 236)); ctx.setLineWidth(22); ctx.setLineCap(.round); ctx.setLineJoin(.round)
let pulse = CGMutablePath()
pulse.move(to: CGPoint(x: 440, y: 470)); pulse.addLine(to: CGPoint(x: 480, y: 470))
pulse.addLine(to: CGPoint(x: 505, y: 420)); pulse.addLine(to: CGPoint(x: 535, y: 520))
pulse.addLine(to: CGPoint(x: 560, y: 470)); pulse.addLine(to: CGPoint(x: 590, y: 470))
ctx.addPath(pulse); ctx.strokePath()

guard let image = ctx.makeImage() else { exit(1) }
let rep = NSBitmapImageRep(cgImage: image)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
print("wrote \(out)")
