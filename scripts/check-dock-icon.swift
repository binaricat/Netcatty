// Compare AppKit's current icon with the original art in the same sRGB space.
// macOS may redraw 1024-point art at 2048 pixels on a Retina display.
import AppKit
import Foundation

func sample(_ path: URL) -> [UInt8] {
    let n = 40
    let ctx = CGContext(data: nil, width: n, height: n, bitsPerComponent: 8,
                        bytesPerRow: n * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let image = NSImage(contentsOf: path)!
    ctx.interpolationQuality = .high
    ctx.draw(image.cgImage(forProposedRect: nil, context: nil, hints: nil)!,
             in: CGRect(x: 0, y: 0, width: n, height: n))
    return Array(UnsafeBufferPointer(start: ctx.data!.assumingMemoryBound(to: UInt8.self), count: n * n * 4))
}

let source = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let capture = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let candidates = try FileManager.default.contentsOfDirectory(at: source, includingPropertiesForKeys: nil)
    .filter { $0.pathExtension == "png" }
    .map { ($0.deletingPathExtension().lastPathComponent, sample($0)) }
precondition(candidates.count == 12)
for (name, _) in candidates.sorted(by: { $0.0 < $1.0 }) {
    let shown = sample(capture.appendingPathComponent(name + ".tiff"))
    let matches = candidates.map { id, pixels in
        (id, zip(shown, pixels).reduce(0) { $0 + abs(Int($1.0) - Int($1.1)) })
    }.sorted { $0.1 < $1.1 }
    precondition(matches[0].0 == name && matches[0].1 < 2 * shown.count && matches[0].1 * 2 < matches[1].1,
                 "Unexpected Dock art for \(name): \(matches.prefix(2))")
    print("Dock confirmed \(name)")
}
