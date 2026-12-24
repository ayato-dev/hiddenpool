// Gives the main monitor of a build machine another size: swift monitor.swift 1920 1080
import CoreGraphics

let wanted = CommandLine.arguments.dropFirst().compactMap { Int($0) }
let monitor = CGMainDisplayID()
let modes = CGDisplayCopyAllDisplayModes(monitor, nil) as? [CGDisplayMode] ?? []
for mode in modes { print(mode.width, mode.height) }
guard let mode = modes.first(where: { [$0.width, $0.height] == wanted }) else {
    fatalError("there is no such size")
}
// For as long as somebody is signed in: otherwise it ends together with this program.
var change: CGDisplayConfigRef?
CGBeginDisplayConfiguration(&change)
CGConfigureDisplayWithDisplayMode(change, monitor, mode, nil)
guard CGCompleteDisplayConfiguration(change, .forSession) == .success else {
    fatalError("the size stays as it was")
}
