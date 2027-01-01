// scale.swift : our own pictures made smaller by public functions of CoreGraphics, ImageIO and Accelerate; only the pixels come back
//   scale files OUT PNG..   : each picture brought to a longer side of 1,024 by every function -> OUT/NAME-FUNCTION.bgra
//   scale sweep OUT A B STEP : for every width A...B a row of noise, 64 rows high, brought to 1,024 columns by the thumbnail and by drawing with high interpolation -> OUT/wide-FUNCTION.raw, 1,024 bytes a width; the same turned -> tall-
import Foundation
import CoreGraphics
import ImageIO
import Accelerate
let space = CGColorSpace(name: CGColorSpace.sRGB)!, info = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
func context(_ w: Int, _ h: Int) -> CGContext { CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space, bitmapInfo: info)! }
func pixels(_ i: CGImage) -> [UInt8] { let c = context(i.width, i.height); c.setBlendMode(.copy); c.interpolationQuality = .none; c.draw(i, in: CGRect(x: 0, y: 0, width: i.width, height: i.height)); return Array(UnsafeBufferPointer(start: c.data!.assumingMemoryBound(to: UInt8.self), count: i.width * i.height * 4)) }
func target(_ w: Int, _ h: Int) -> (Int, Int) { let l = Double(max(w, h)); return (max(1, Int((Double(w) * 1024 / l).rounded())), max(1, Int((Double(h) * 1024 / l).rounded()))) }
func drawn(_ i: CGImage, _ q: CGInterpolationQuality) -> (Int, Int, [UInt8]) { let (w, h) = target(i.width, i.height); let c = context(w, h); c.interpolationQuality = q; c.draw(i, in: CGRect(x: 0, y: 0, width: w, height: h)); return (w, h, Array(UnsafeBufferPointer(start: c.data!.assumingMemoryBound(to: UInt8.self), count: w * h * 4))) }
func thumbnail(_ s: CGImageSource) -> (Int, Int, [UInt8]) { let i = CGImageSourceCreateThumbnailAtIndex(s, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: 1024] as CFDictionary)!; return (i.width, i.height, pixels(i)) }
func scaled(_ i: CGImage, _ flags: Int) -> (Int, Int, [UInt8]) {
    var p = pixels(i); let (w, h) = target(i.width, i.height); var o = [UInt8](repeating: 0, count: w * h * 4)
    p.withUnsafeMutableBytes { a in o.withUnsafeMutableBytes { b in
        var s = vImage_Buffer(data: a.baseAddress!, height: vImagePixelCount(i.height), width: vImagePixelCount(i.width), rowBytes: i.width * 4), d = vImage_Buffer(data: b.baseAddress!, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w * 4)
        vImageScale_ARGB8888(&s, &d, nil, vImage_Flags(flags)) } }
    return (w, h, o)
}
let a = CommandLine.arguments, out = a[2]
if a[1] == "files" {
    for p in a[3...] {
        let s = CGImageSourceCreateWithURL(URL(fileURLWithPath: p) as CFURL, nil)!, i = CGImageSourceCreateImageAtIndex(s, 0, nil)!, n = p.split(separator: "/").reversed()[3]
        for (f, r) in [("thumb", thumbnail(s)), ("default", drawn(i, .default)), ("low", drawn(i, .low)), ("medium", drawn(i, .medium)), ("high", drawn(i, .high)), ("vimage", scaled(i, 0)), ("vimagehq", scaled(i, Int(kvImageHighQualityResampling)))] {
            try! Data(r.2).write(to: URL(fileURLWithPath: "\(out)/\(n)-\(f)-\(r.0)x\(r.1).bgra")) } }
} else {
    var files = [String: Data](), seed: UInt32 = 20270101
    let noise = (0..<8192).map { _ -> UInt8 in seed = seed &* 1664525 &+ 1013904223; return UInt8(seed >> 24) }
    for n in stride(from: Int(a[3])!, through: Int(a[4])!, by: Int(a[5])!) {
        for tall in [false, true] {
            let (w, h) = tall ? (64, n) : (n, 64), c = context(w, h), d = c.data!.assumingMemoryBound(to: UInt8.self)
            for y in 0..<h { for x in 0..<w { let v = noise[tall ? y : x]; for k in 0..<3 { d[(y * w + x) * 4 + k] = v }; d[(y * w + x) * 4 + 3] = 255 } }
            let i = c.makeImage()!, m = NSMutableData(), t = CGImageDestinationCreateWithData(m, "public.png" as CFString, 1, nil)!; CGImageDestinationAddImage(t, i, nil); CGImageDestinationFinalize(t)
            for (f, r) in [("thumb", thumbnail(CGImageSourceCreateWithData(m, nil)!)), ("high", drawn(i, .high)), ("default", drawn(i, .default))] {
                precondition(max(r.0, r.1) == 1024); let at = tall ? { (r.0 / 2 + $0 * r.0) * 4 } : { (r.1 / 2 * r.0 + $0) * 4 }
                files["\(tall ? "tall" : "wide")-\(f)", default: Data()].append(contentsOf: (0..<1024).map { r.2[at($0)] }) } } }
    for (k, v) in files { try! v.write(to: URL(fileURLWithPath: "\(out)/\(k).raw")) }
}
