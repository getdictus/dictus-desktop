// glide <x0> <y0> <x1> <y1>: moves the pointer in small steps over 1 s (cursor warp only, posts no event)
import CoreGraphics
import Foundation
let a = CommandLine.arguments.dropFirst().map { Double($0)! }
CGAssociateMouseAndMouseCursorPosition(1)
for i in 0...60 { let t = Double(i) / 60
  CGWarpMouseCursorPosition(CGPoint(x: a[0] + (a[2]-a[0])*t, y: a[1] + (a[3]-a[1])*t)); usleep(16000) }
