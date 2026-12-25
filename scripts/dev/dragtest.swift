// Drags things into and out of a running LiteNotch with the real pointer, to test the shelf.
//
//   swiftc -O -o /tmp/dragtest scripts/dev/dragtest.swift
//   /tmp/dragtest in url|promise|image <file> [screenshot.png]   drags the file onto the notch
//   /tmp/dragtest out <x> <y> [screenshot.png]                   drags from a point into a test window
//
// Points count from the top left of the main display. The pointer goes back to where it was.
import AppKit

let args = CommandLine.arguments
let screen = NSScreen.screens[0].frame

final class Source: NSView, NSDraggingSource, NSFilePromiseProviderDelegate {
    var started = false
    let mode = args[2]
    let file = URL(fileURLWithPath: args.count > 3 ? args[3] : "/")

    func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor c: NSDraggingContext) -> NSDragOperation { .copy }
    func draggingSession(_ s: NSDraggingSession, endedAt p: NSPoint, operation: NSDragOperation) {
        print("source: ended, operation \(operation.rawValue)")
    }
    func filePromiseProvider(_ p: NSFilePromiseProvider, fileNameForType type: String) -> String { file.lastPathComponent }
    func filePromiseProvider(_ p: NSFilePromiseProvider, writePromiseTo url: URL, completionHandler done: @escaping (Error?) -> Void) {
        Thread.sleep(forTimeInterval: 0.6)
        do { try FileManager.default.copyItem(at: file, to: url); done(nil) } catch { done(error) }
    }
    override func draw(_ r: NSRect) { NSColor.systemTeal.setFill(); r.fill() }
    override func mouseDown(with e: NSEvent) {}
    override func mouseDragged(with e: NSEvent) {
        guard !started else { return }
        started = true
        let writer: NSPasteboardWriting
        switch mode {
        case "promise":
            writer = NSFilePromiseProvider(fileType: "public.data", delegate: self)
        case "image":
            let item = NSPasteboardItem()
            item.setData(try! Data(contentsOf: file), forType: .png)
            writer = item
        default:
            writer = file as NSURL
        }
        let item = NSDraggingItem(pasteboardWriter: writer)
        item.setDraggingFrame(NSRect(x: 10, y: 10, width: 48, height: 48), contents: NSWorkspace.shared.icon(forFile: file.path))
        beginDraggingSession(with: [item], event: e, source: self)
    }
}

final class Target: NSView {
    override func draw(_ r: NSRect) { NSColor.systemIndigo.setFill(); r.fill() }
    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { .copy }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        for item in info.draggingPasteboard.pasteboardItems ?? [] {
            let text = item.string(forType: .fileURL) ?? item.string(forType: .string) ?? "?"
            print("target: received \(text.prefix(200))")
        }
        return true
    }
}

func post(_ type: CGEventType, _ p: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
}
func glide(from a: CGPoint, to b: CGPoint, steps: Int = 24) {
    for i in 1...steps {
        let t = CGFloat(i) / CGFloat(steps)
        post(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t))
        usleep(16_000)
    }
}
func shoot(_ path: String?) {
    guard let path else { return }
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-R", "\(Int(screen.midX) - 400),0,800,260", path]
    try? p.run()
    p.waitUntilExit()
}
/// Whether the window that would get a click at p belongs to LiteNotch. Anything else is somebody's work.
func isLiteNotch(at p: CGPoint) -> Bool {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    for window in list {
        guard let owner = window["kCGWindowOwnerName"] as? String,
            let bounds = window["kCGWindowBounds"] as? NSDictionary,
            let frame = CGRect(dictionaryRepresentation: bounds), frame.contains(p),
            window["kCGWindowOwnerPID"] as? Int32 != getpid(), (window["kCGWindowLayer"] as? Int ?? 0) < 100
        else { continue }
        return ["lite-notch", "LiteNotch"].contains(owner)
    }
    return false
}
func stop(_ why: String) -> Never {
    print("stopped: \(why)")
    exit(1)
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let center = CGPoint(x: screen.midX - 200, y: 620)
let frame = NSRect(x: center.x - 60, y: screen.height - center.y - 40, width: 120, height: 80)
let window = NSPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
window.level = .floating
let into = args[1] == "in"
if into {
    window.contentView = Source()
} else {
    let target = Target()
    target.registerForDraggedTypes([.fileURL, .string])
    window.contentView = target
}
window.orderFrontRegardless()

DispatchQueue.global().async {
    let before = CGEvent(source: nil)!.location
    usleep(400_000)
    if into {
        let notch = CGPoint(x: screen.midX, y: 12), inside = CGPoint(x: screen.midX + 40, y: 120)
        if !isLiteNotch(at: notch) { stop("LiteNotch is not at the top of the screen") }
        post(.mouseMoved, center)
        usleep(80_000)
        post(.leftMouseDown, center)
        glide(from: center, to: notch)
        usleep(700_000)
        glide(from: notch, to: inside, steps: 8)
        usleep(200_000)
        shoot(args.count > 4 ? args[4] : nil)
        if !isLiteNotch(at: inside) {
            glide(from: inside, to: center)
            post(.leftMouseUp, center)
            stop("the panel did not open")
        }
        post(.leftMouseUp, inside)
        usleep(1_500_000)
    } else {
        let from = CGPoint(x: Double(args[2])!, y: Double(args[3])!)
        if !isLiteNotch(at: from) { stop("LiteNotch is not under that point") }
        post(.mouseMoved, from)
        usleep(200_000)
        post(.leftMouseDown, from)
        glide(from: from, to: center)
        usleep(300_000)
        shoot(args.count > 4 ? args[4] : nil)
        post(.leftMouseUp, center)
        usleep(700_000)
    }
    post(.mouseMoved, before)
    usleep(700_000)
    exit(0)
}
app.run()
