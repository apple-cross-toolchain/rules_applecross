// thumb-noise.swift OUT : our own noise brought to 1,024 by CGImageSourceCreateThumbnailAtIndex: rows of 64 equal lines each, and eleven pictures of plain noise (a first run had the widths 2,050, 2,051, 2,053, 2,060 and 2,061 with the seed 77)
import Foundation
import CoreGraphics
import ImageIO
let out = CommandLine.arguments[1]
var seed: UInt32 = 77
func next() -> UInt8 { seed = seed &* 1664525 &+ 1013904223; return UInt8(seed >> 24) }
func context(_ w: Int, _ h: Int) -> CGContext { CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)! }
func thumb(_ c: CGContext, _ size: Int) -> (Int, Int, Data) {
    let m = NSMutableData(), t = CGImageDestinationCreateWithData(m, "public.png" as CFString, 1, nil)!
    CGImageDestinationAddImage(t, c.makeImage()!, nil); CGImageDestinationFinalize(t)
    let i = CGImageSourceCreateThumbnailAtIndex(CGImageSourceCreateWithData(m, nil)!, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: size] as CFDictionary)!
    let d = context(i.width, i.height); d.interpolationQuality = .none; d.draw(i, in: CGRect(x: 0, y: 0, width: i.width, height: i.height))
    return (i.width, i.height, Data(bytes: d.data!, count: i.width * i.height * 4))
}
// rows: N and the size asked for
for (n, size, pictures) in [(1025, 1024, 12), (1026, 1024, 8), (1029, 1024, 8), (1030, 1024, 4), (4101, 1024, 8), (4097, 1024, 8), (3001, 1024, 8), (8001, 1024, 2)] {
    var source = Data(), got = Data(); let bands = n < 1600 ? 15 : 24, thick = 64
    for _ in 0..<pictures {
        let c = context(n, bands * thick), d = c.data!.assumingMemoryBound(to: UInt8.self)
        for b in 0..<bands {
            let row = (0..<n).map { _ in next() }; source.append(contentsOf: row)
            for y in b * thick..<(b + 1) * thick { for x in 0..<n { let v = row[x]; for k in 0..<3 { d[(y * n + x) * 4 + k] = v }; d[(y * n + x) * 4 + 3] = 255 } }
        }
        let r = thumb(c, size); precondition(r.0 == size)
        for b in 0..<bands { let y = (b * 2 + 1) * r.1 / (2 * bands); got.append(contentsOf: (0..<size).map { r.2[(y * size + $0) * 4] }) }
    }
    try! source.write(to: URL(fileURLWithPath: "\(out)/rows-\(n)-\(size).in")); try! got.write(to: URL(fileURLWithPath: "\(out)/rows-\(n)-\(size).out")); print(n, size, "ok"); fflush(stdout)
}
for (w, h) in [(2055, 1031), (1537, 2050), (1026, 1025), (2049, 1025), (2051, 2051), (3001, 1999), (1999, 2500), (4099, 2050), (1029, 700), (1500, 1028), (2600, 300)] {
    let c = context(w, h), d = c.data!.assumingMemoryBound(to: UInt8.self); var s = Data()
    for i in 0..<w * h { let v = next(); s.append(v); for k in 0..<3 { d[i * 4 + k] = v }; d[i * 4 + 3] = 255 }
    let r = thumb(c, 1024); try! s.write(to: URL(fileURLWithPath: "\(out)/noise-\(w)x\(h).in")); try! Data((0..<r.0 * r.1).map { r.2[$0 * 4] }).write(to: URL(fileURLWithPath: "\(out)/noise-\(w)x\(h)-\(r.0)x\(r.1).out")); print(w, h, r.0, r.1); fflush(stdout)
}
print("DONE")
