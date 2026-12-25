import AppKit
import CoreGraphics
import Foundation

// Swallows the Command-V events posted by one process and logs them, so a paste under test
// reaches no app. Build and run: swiftc -O tapguard.swift -o /tmp/tapguard && /tmp/tapguard <pid> 8
var targetPid: Int64 = 0
let args = CommandLine.arguments
targetPid = Int64(args[1]) ?? 0
let seconds = Double(args[2]) ?? 5
let mask = (1 << CGEventType.keyDown.rawValue) | (1 << CGEventType.keyUp.rawValue)
let cb: CGEventTapCallBack = { _, type, event, _ in
    let key = event.getIntegerValueField(.keyboardEventKeycode)
    let pid = event.getIntegerValueField(.eventSourceUnixProcessID)
    let cmd = event.flags.contains(.maskCommand)
    if (key == 9 && cmd) || key == 79 {
        let front = NSWorkspace.shared.frontmostApplication?.localizedName ?? "?"
        let swallow = pid == targetPid || key == 79
        print("seen key=\(key) cmd=\(cmd) type=\(type.rawValue) sourcePid=\(pid) front=\(front) swallowed=\(swallow)")
        fflush(stdout)
        if swallow { return nil }
    }
    return Unmanaged.passUnretained(event)
}
guard let tap = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap, eventsOfInterest: CGEventMask(mask), callback: cb, userInfo: nil) else {
    print("tap failed"); exit(1)
}
let src = CFMachPortCreateRunLoopSource(nil, tap, 0)
CFRunLoopAddSource(CFRunLoopGetMain(), src, .commonModes)
CGEvent.tapEnable(tap: tap, enable: true)
print("tap ready"); fflush(stdout)
DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { exit(0) }
CFRunLoopRun()
