// Records ONLY the Dictus overlay window (ScreenCaptureKit window filter, plain grey behind it).
// usage: rec <pid> <seconds> <outdir>
import AVFoundation
import ScreenCaptureKit
import CoreImage
import AppKit
let args = CommandLine.arguments
let pid = pid_t(args[1])!, secs = Double(args[2])!, out = URL(fileURLWithPath: args[3])
try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
let W = 800, H = 168
final class Rec: NSObject, SCStreamOutput, SCStreamDelegate {
  let q = DispatchQueue(label: "rec")
  var rows: [String] = ["idx,display_ms,status,pill,circle_left,circle_top_center,circle_center_edge"]
  var n = 0, writer: AVAssetWriter, input: AVAssetWriterInput, ad: AVAssetWriterInputPixelBufferAdaptor
  var started = false, lastPng = 0.0
  let ctx = CIContext(), pq = DispatchQueue(label: "png")
  override init() {
    writer = try! AVAssetWriter(outputURL: out.appendingPathComponent("overlay.mp4"), fileType: .mp4)
    input = AVAssetWriterInput(mediaType: .video, outputSettings: [AVVideoCodecKey: AVVideoCodecType.h264, AVVideoCompressionPropertiesKey: [AVVideoAverageBitRateKey: 6_000_000], AVVideoWidthKey: W, AVVideoHeightKey: H])
    input.expectsMediaDataInRealTime = true
    ad = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: nil)
    writer.add(input); writer.startWriting()
  }
  func stream(_ s: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of t: SCStreamOutputType) {
    guard let a = (CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
      let st = a[.status] as? Int else { return }
    let pts = CMSampleBufferGetPresentationTimeStamp(sb)
    let ms = pts.seconds * 1000
    guard st == SCFrameStatus.complete.rawValue, let pb = sb.imageBuffer else {
      if st != SCFrameStatus.idle.rawValue { rows.append("-1,\(ms),\(st),,,,") }
      return
    }
    CVPixelBufferLockBaseAddress(pb, .readOnly)
    let p = CVPixelBufferGetBaseAddress(pb)!.assumingMemoryBound(to: UInt8.self), bpr = CVPixelBufferGetBytesPerRow(pb)
    func g(_ x: Int, _ y: Int) -> UInt8 { p[y * bpr + x * 4 + 1] }
    // 2x pixels. pill: x 0..600, circle: x 616..784, both y 0..168
    rows.append("\(n),\(ms),\(st),\(g(20, 84)),\(g(630, 84)),\(g(700, 6)),\(g(640, 30))")
    CVPixelBufferUnlockBaseAddress(pb, .readOnly)
    if !started { writer.startSession(atSourceTime: pts); started = true }
    if input.isReadyForMoreMediaData { ad.append(pb, withPresentationTime: pts) }
    n += 1
    if ms - lastPng >= 32, let cg = ctx.createCGImage(CIImage(cvPixelBuffer: pb), from: CGRect(x: 0, y: 0, width: W, height: H)) {
      lastPng = ms
      let u = out.appendingPathComponent(String(format: "f_%.0f.png", ms))
      pq.async { try? NSBitmapImageRep(cgImage: cg).representation(using: .png, properties: [:])?.write(to: u) }
    }
  }
  func stream(_ s: SCStream, didStopWithError e: Error) { print("stopped:", e) }
}
let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
let ws = content.windows.filter { $0.owningApplication?.processID == pid }
for w in ws { print("window", w.windowID, w.title ?? "-", w.frame, w.isOnScreen) }
guard let w = ws.first(where: { $0.title == "Recording" && $0.frame.height < 200 }) else { print("NO OVERLAY"); exit(2) }
let bg = CGColor(gray: 0.8, alpha: 1)
let c = SCStreamConfiguration()
c.width = W; c.height = H; c.minimumFrameInterval = CMTime(value: 1, timescale: 120); c.showsCursor = true
c.pixelFormat = kCVPixelFormatType_32BGRA; c.backgroundColor = bg; c.queueDepth = 8; c.ignoreShadowsSingleWindow = true
let r = Rec()
let s = SCStream(filter: SCContentFilter(desktopIndependentWindow: w), configuration: c, delegate: r)
try s.addStreamOutput(r, type: .screen, sampleHandlerQueue: r.q)
try await s.startCapture()
print("READY"); fflush(stdout)
try await Task.sleep(nanoseconds: UInt64(secs * 1e9))
try? await s.stopCapture()
r.input.markAsFinished()
if r.started { await r.writer.finishWriting() }
try r.rows.joined(separator: "\n").write(to: out.appendingPathComponent("frames.csv"), atomically: true, encoding: .utf8)
r.pq.sync {}
print("frames", r.n)
exit(0)
