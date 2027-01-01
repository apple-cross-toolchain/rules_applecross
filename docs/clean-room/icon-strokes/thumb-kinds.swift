// thumb-kinds.swift OUT : our own noise as PNGs in grey, with opacity and both, brought to 1,024 by CGImageSourceCreateThumbnailAtIndex
import Foundation
import CoreGraphics
import ImageIO
let out = CommandLine.arguments[1]; var seed: UInt32 = 1234
func next() -> UInt8 { seed = seed &* 1664525 &+ 1013904223; return UInt8(seed >> 24) }
for (w, h) in [(1500, 1400), (2601, 2500), (1027, 1000)] { for (name, n) in [("grey", 1), ("rgba", 4), ("greya", 2), ("rgb", 3)] {
    let b = Data((0..<w * h * n).map { _ in next() })
    let info = n == 4 || n == 2 ? CGImageAlphaInfo.last.rawValue : CGImageAlphaInfo.none.rawValue
    let i = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 8 * n, bytesPerRow: w * n, space: n < 3 ? CGColorSpace(name: CGColorSpace.genericGrayGamma2_2)! : CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: info), provider: CGDataProvider(data: b as CFData)!, decode: nil, shouldInterpolate: false, intent: .defaultIntent)!
    let m = NSMutableData(), t = CGImageDestinationCreateWithData(m, "public.png" as CFString, 1, nil)!; CGImageDestinationAddImage(t, i, nil); CGImageDestinationFinalize(t)
    let r = CGImageSourceCreateThumbnailAtIndex(CGImageSourceCreateWithData(m, nil)!, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: 1024] as CFDictionary)!
    let raw = r.dataProvider!.data! as Data
    print(name, w, h, "->", r.width, r.height, r.bitsPerPixel, r.bytesPerRow, r.bitmapInfo.rawValue, r.alphaInfo.rawValue)
    try! b.write(to: URL(fileURLWithPath: "\(out)/\(name)-\(w)x\(h).in")); try! raw.write(to: URL(fileURLWithPath: "\(out)/\(name)-\(w)x\(h)-\(r.width)x\(r.height)-\(r.bitsPerPixel)-\(r.bytesPerRow)-\(r.bitmapInfo.rawValue).out"))
} }
