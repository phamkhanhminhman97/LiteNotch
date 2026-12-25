import AppKit
import Foundation
import MediaPlayer

// Registers as the system's now playing app without producing sound, to test the media page.
// Build and run: swiftc -O npfixture.swift -o /tmp/npfixture && /tmp/npfixture 30
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let center = MPNowPlayingInfoCenter.default()
let cc = MPRemoteCommandCenter.shared()
func log(_ s: String) { print(s); fflush(stdout) }
cc.playCommand.addTarget { _ in log("cmd play"); center.playbackState = .playing; return .success }
cc.pauseCommand.addTarget { _ in log("cmd pause"); center.playbackState = .paused; return .success }
cc.togglePlayPauseCommand.addTarget { _ in
    log("cmd toggle")
    center.playbackState = (center.playbackState == .playing ? .paused : .playing)
    return .success
}
cc.nextTrackCommand.addTarget { _ in log("cmd next"); return .success }
cc.previousTrackCommand.addTarget { _ in log("cmd prev"); return .success }
let img = NSImage(size: NSSize(width: 200, height: 200))
img.lockFocus()
NSColor.systemTeal.setFill()
NSRect(x: 0, y: 0, width: 200, height: 200).fill()
NSColor.white.setFill()
NSBezierPath(ovalIn: NSRect(x: 60, y: 60, width: 80, height: 80)).fill()
img.unlockFocus()
let art = MPMediaItemArtwork(boundsSize: img.size) { _ in img }
center.nowPlayingInfo = [
    MPMediaItemPropertyTitle: "LiteNotch Test Track",
    MPMediaItemPropertyArtist: "Fixture Artist",
    MPMediaItemPropertyAlbumTitle: "Fixture Album",
    MPMediaItemPropertyPlaybackDuration: 240.0,
    MPNowPlayingInfoPropertyElapsedPlaybackTime: 30.0,
    MPNowPlayingInfoPropertyPlaybackRate: 1.0,
    MPMediaItemPropertyArtwork: art,
]
center.playbackState = .playing
log("fixture ready")
let seconds = Double(CommandLine.arguments.dropFirst().first ?? "120") ?? 120
DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { log("fixture exit"); exit(0) }
app.run()
