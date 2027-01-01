// sines.swift ARGS OUT : the sine of each of our numbers (rounding.py's args.f32) by four public functions, in single precision
import Foundation
import Accelerate
import simd
let a = try! Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])).withUnsafeBytes { Array($0.bindMemory(to: Float.self)) }
var n = Int32(a.count), v = [Float](repeating: 0, count: a.count), w = v
vvsinf(&v, a, &n)
for i in stride(from: 0, to: a.count - 3, by: 4) {
    let s = simd.sin(SIMD4<Float>(a[i], a[i + 1], a[i + 2], a[i + 3]))
    for k in 0..<4 { w[i + k] = s[k] }
}
for (name, r) in [("sinf", a.map { sinf($0) }), ("vvsinf", v), ("simd", w), ("double", a.map { Float(sin(Double($0))) })] {
    try! r.withUnsafeBytes { Data($0) }.write(to: URL(fileURLWithPath: CommandLine.arguments[2] + "/" + name + ".f32"))
}
print("sines", a.count)
