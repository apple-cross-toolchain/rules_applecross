// vimage-halves.swift OUT : our own noise halved by vImageScale_ARGB8888 with high quality resampling: rows of 64 equal lines, the same turned, and plain noise
import Foundation
import Accelerate
let out = CommandLine.arguments[1]; var seed: UInt32 = 99
func next() -> UInt8 { seed = seed &* 1664525 &+ 1013904223; return UInt8(seed >> 24) }
func scale(_ s: [UInt8], _ w: Int, _ h: Int, _ dw: Int, _ dh: Int) -> [UInt8] {
    var s = s, o = [UInt8](repeating: 0, count: dw * dh * 4)
    s.withUnsafeMutableBytes { a in o.withUnsafeMutableBytes { b in
        var p = vImage_Buffer(data: a.baseAddress!, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w * 4), q = vImage_Buffer(data: b.baseAddress!, height: vImagePixelCount(dh), width: vImagePixelCount(dw), rowBytes: dw * 4)
        precondition(vImageScale_ARGB8888(&p, &q, nil, vImage_Flags(kvImageHighQualityResampling)) == 0) } }
    return o
}
for n in [2050, 2051, 2053, 2061, 3001, 4101] { for tall in [false, true] {
    var source = Data(), got = Data(); let bands = 32, t = 64, m = n / 2
    var p = [UInt8](repeating: 255, count: n * bands * t * 4); let w = tall ? bands * t : n, h = tall ? n : bands * t
    for b in 0..<bands { let row = (0..<n).map { _ in next() }; source.append(contentsOf: row)
        for y in b * t..<(b + 1) * t { for x in 0..<n { let i = tall ? x * w + y : y * w + x; for k in 0..<3 { p[i * 4 + k] = row[x] } } } }
    let dw = tall ? bands * t / 2 : m, dh = tall ? m : bands * t / 2, r = scale(p, w, h, dw, dh)
    for b in 0..<bands { let y = b * t / 2 + t / 4; got.append(contentsOf: (0..<m).map { r[(tall ? $0 * dw + y : y * dw + $0) * 4] }) }
    try! source.write(to: URL(fileURLWithPath: "\(out)/v-\(n)-\(tall ? "tall" : "wide").in")); try! got.write(to: URL(fileURLWithPath: "\(out)/v-\(n)-\(tall ? "tall" : "wide").out")) } }
for (w, h) in [(2055, 1031), (1537, 2050), (2051, 2051), (3001, 1999), (1999, 2500), (4099, 2050), (2600, 300)] {
    var p = [UInt8](repeating: 255, count: w * h * 4), s = Data(); for i in 0..<w * h { let v = next(); s.append(v); for k in 0..<3 { p[i * 4 + k] = v } }
    let r = scale(p, w, h, w / 2, h / 2); try! s.write(to: URL(fileURLWithPath: "\(out)/vn-\(w)x\(h).in")); try! Data((0..<(w / 2) * (h / 2)).map { r[$0 * 4] }).write(to: URL(fileURLWithPath: "\(out)/vn-\(w)x\(h).out"))
}
print("DONE")
