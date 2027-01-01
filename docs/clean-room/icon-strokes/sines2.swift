// sines2.swift GEN OUT : the sine of each of our numbers by public functions, in single precision: line.py's args.f32, and sin(pi x) of its turns.f32
import Foundation
import Accelerate
import simd
let gen = CommandLine.arguments[1], out = CommandLine.arguments[2]
func read(_ name: String) -> [Float] { try! Data(contentsOf: URL(fileURLWithPath: gen + "/" + name)).withUnsafeBytes { Array($0.bindMemory(to: Float.self)) } }
func lanes(_ a: [Float], _ f: (SIMD4<Float>) -> SIMD4<Float>) -> [Float] {
    var w = a
    for i in stride(from: 0, to: a.count, by: 4) {
        var v = SIMD4<Float>()
        for k in 0..<4 where i + k < a.count { v[k] = a[i + k] }
        let s = f(v)
        for k in 0..<4 where i + k < a.count { w[i + k] = s[k] }
    }
    return w
}
let a = read("args.f32"), t = read("turns.f32")
var n = Int32(a.count), v = a, s = a, c = a, m = Int32(t.count), p = t
vvsinf(&v, a, &n); vvsincosf(&s, &c, a, &n); vvsinpif(&p, t, &m)
for (name, r) in [("sinf", a.map { sinf($0) }), ("vvsinf", v), ("vvsincosf", s), ("simd", lanes(a) { simd.sin($0) }), ("double", a.map { Float(sin(Double($0))) }),
                  ("sinpif", t.map { __sinpif($0) }), ("vvsinpif", p), ("simdpi", lanes(t) { simd.sinpi($0) })] {
    try! r.withUnsafeBytes { Data($0) }.write(to: URL(fileURLWithPath: out + "/" + name + ".f32"))
}
print("sines", a.count, t.count)
