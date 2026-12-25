// Draws the app icon and writes packaging/AppIcon.icns and docs/icon.png. Run from the repo root.
//
//   swift scripts/dev/icon.swift
import AppKit

let space = CGColorSpace(name: CGColorSpace.sRGB)!

func color(_ hex: Int, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        colorSpace: space,
        components: [
            CGFloat(hex >> 16 & 255) / 255, CGFloat(hex >> 8 & 255) / 255, CGFloat(hex & 255) / 255, alpha,
        ])!
}

func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ radius: CGFloat) -> CGPath {
    CGPath(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerWidth: radius, cornerHeight: radius, transform: nil)
}

/// A notch hanging from the line y = top, with the outward curves of the MacBook notch.
func notch(center: CGFloat, top: CGFloat, width: CGFloat, height: CGFloat, shoulder: CGFloat, radius: CGFloat) -> CGPath {
    let (left, right, bottom) = (center - width / 2, center + width / 2, top + height)
    let path = CGMutablePath()
    path.move(to: CGPoint(x: left - shoulder, y: top))
    path.addQuadCurve(to: CGPoint(x: left, y: top + shoulder), control: CGPoint(x: left, y: top))
    path.addArc(tangent1End: CGPoint(x: left, y: bottom), tangent2End: CGPoint(x: right, y: bottom), radius: radius)
    path.addArc(tangent1End: CGPoint(x: right, y: bottom), tangent2End: CGPoint(x: right, y: top), radius: radius)
    path.addLine(to: CGPoint(x: right, y: top + shoulder))
    path.addQuadCurve(to: CGPoint(x: right + shoulder, y: top), control: CGPoint(x: right, y: top))
    path.closeSubpath()
    return path
}

/// Draws on a 1024 point canvas whose y axis points down. Shadows ignore the canvas scale, so they need it passed in.
func draw(_ c: CGContext, scale: CGFloat) {
    let tile = box(100, 100, 824, 824, 186)

    c.saveGState()
    c.setShadow(offset: CGSize(width: 0, height: -10 * scale), blur: 24 * scale, color: color(0x000000, 0.3))
    c.addPath(tile)
    c.setFillColor(color(0xFFA51F))
    c.fillPath()
    c.restoreGState()

    c.saveGState()
    c.addPath(tile)
    c.clip()
    let gradient = CGGradient(colorsSpace: space, colors: [color(0xFFC83D), color(0xFF8A1F)] as CFArray, locations: [0, 1])!
    c.drawLinearGradient(gradient, start: CGPoint(x: 0, y: 100), end: CGPoint(x: 0, y: 924), options: [])

    // A clipboard whose clip is the notch.
    c.saveGState()
    c.setShadow(offset: CGSize(width: 0, height: -14 * scale), blur: 36 * scale, color: color(0x7A3300, 0.4))
    c.addPath(box(252, 236, 520, 580, 84))
    c.setFillColor(color(0xFFFFFF))
    c.fillPath()
    c.restoreGState()
    c.setFillColor(color(0xFF8A1F))
    c.addPath(box(340, 476, 344, 60, 30))
    c.addPath(box(340, 604, 212, 60, 30))
    c.fillPath()

    c.addPath(notch(center: 512, top: 100, width: 360, height: 250, shoulder: 48, radius: 84))
    c.setFillColor(color(0x0B0B0D))
    c.fillPath()
    c.restoreGState()
}

func png(_ pixels: Int) -> Data {
    let c = CGContext(
        data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: space,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let scale = CGFloat(pixels) / 1024
    c.translateBy(x: 0, y: CGFloat(pixels))
    c.scaleBy(x: scale, y: -scale)
    draw(c, scale: scale)
    return NSBitmapImageRep(cgImage: c.makeImage()!).representation(using: .png, properties: [:])!
}

let set = FileManager.default.temporaryDirectory.appendingPathComponent("LiteNotch-\(getpid()).iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    try png(points).write(to: set.appendingPathComponent("icon_\(points)x\(points).png"))
    try png(points * 2).write(to: set.appendingPathComponent("icon_\(points)x\(points)@2x.png"))
}
let tool = Process()
tool.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
tool.arguments = ["-c", "icns", set.path, "-o", "packaging/AppIcon.icns"]
try tool.run()
tool.waitUntilExit()
try FileManager.default.removeItem(at: set)
try png(256).write(to: URL(fileURLWithPath: "docs/icon.png"))
exit(tool.terminationStatus)
