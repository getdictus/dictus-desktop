// warp <x> <y>: moves the pointer (posts no event). now: prints the host clock in ms.
import CoreGraphics
import CoreMedia
let a = CommandLine.arguments
if a.count == 3 { CGWarpMouseCursorPosition(CGPoint(x: Double(a[1])!, y: Double(a[2])!)); CGAssociateMouseAndMouseCursorPosition(1) }
let p = CGEvent(source: nil)!.location
print(String(format: "%.0f %.0f %.0f", CMClockGetTime(CMClockGetHostTimeClock()).seconds * 1000, p.x, p.y))
