// Our own kernel: what the graphics chip gives for one over a number, for every single between 1 and 2 and a sample of other sizes.
import Foundation
import Metal
let source = """
#include <metal_stdlib>
using namespace metal;
kernel void plain(device uint *out [[buffer(0)]], constant uint &first [[buffer(1)]], uint i [[thread_position_in_grid]]) { float x = as_type<float>(first + i); out[i] = as_type<uint>(1.0f / x); }
kernel void quotient(device const float2 *in [[buffer(0)]], device uint4 *out [[buffer(1)]], uint i [[thread_position_in_grid]]) { float2 v = in[i]; out[i] = uint4(as_type<uint>(v.x / v.y), as_type<uint>(v.x * (1.0f / v.y)), as_type<uint>(precise::divide(v.x, v.y)), as_type<uint>(1.0f / v.y)); }
"""
let device = MTLCreateSystemDefaultDevice()!
let n = 1 << 23
var text = "device \(device.name), macOS \(ProcessInfo.processInfo.operatingSystemVersionString)\n"
func run(_ name: String, _ fast: Bool, _ buffers: [MTLBuffer], _ first: UInt32, _ count: Int) throws {
    let options = MTLCompileOptions()
    options.fastMathEnabled = fast
    let state = try device.makeComputePipelineState(function: device.makeLibrary(source: source, options: options).makeFunction(name: name)!)
    let commands = device.makeCommandQueue()!.makeCommandBuffer()!, encoder = commands.makeComputeCommandEncoder()!
    encoder.setComputePipelineState(state)
    for (i, b) in buffers.enumerated() { encoder.setBuffer(b, offset: 0, index: i) }
    if name == "plain" { var f = first; encoder.setBytes(&f, length: 4, index: 1) }
    encoder.dispatchThreads(MTLSize(width: count, height: 1, depth: 1), threadsPerThreadgroup: MTLSize(width: 256, height: 1, depth: 1))
    encoder.endEncoding(); commands.commit(); commands.waitUntilCompleted()
    if let e = commands.error { text += "error \(e)\n" }
}
let to = CommandLine.arguments[1]
for fast in [true, false] {
    let out = device.makeBuffer(length: n * 4, options: .storageModeShared)!
    try run("plain", fast, [out], Float(1).bitPattern, n)
    let got = out.contents().bindMemory(to: UInt32.self, capacity: n)
    // two bits for each: how far the answer is above the single at or below the true value, and one more
    var packed = [UInt8](repeating: 0, count: n / 4), tally = [Int: Int]()
    for i in 0..<n {
        let x = Float(bitPattern: Float(1).bitPattern + UInt32(i)), exact = 1 / Double(x)
        var below = Float(exact); if Double(below) > exact { below = below.nextDown }
        let off = Int(got[i]) - Int(below.bitPattern)
        tally[off, default: 0] += 1
        packed[i / 4] |= UInt8(max(0, min(3, off + 1))) << UInt8(2 * (i % 4))
    }
    text += "fast \(fast): places above the single below the true value: \(tally.sorted { $0.key < $1.key }.map { "\($0.key): \($0.value)" }.joined(separator: ", "))\n"
    try Data(packed).write(to: URL(fileURLWithPath: to + "/recip-\(fast ? "fast" : "plain").bin"))
    // other sizes and signs: does the same mantissa give the same places?
    for power in [-20, -8, -3, 1, 6, 9, 12] {
        let other = device.makeBuffer(length: n * 4, options: .storageModeShared)!
        let scale = Float(sign: .plus, exponent: power, significand: 1)
        try run("plain", fast, [other], scale.bitPattern, n)
        let o = other.contents().bindMemory(to: UInt32.self, capacity: n)
        var same = 0
        for i in 0..<n where Float(bitPattern: o[i]) * scale == Float(bitPattern: got[i]) { same += 1 }
        text += "fast \(fast): times 2^\(power): \(same) of \(n) the same\n"
    }
    // quotients: a division is the product with the reciprocal?
    var g = SystemRandomNumberGenerator()
    let m = 1 << 20, pairs = device.makeBuffer(length: m * 8, options: .storageModeShared)!, answers = device.makeBuffer(length: m * 16, options: .storageModeShared)!
    let p = pairs.contents().bindMemory(to: SIMD2<Float>.self, capacity: m)
    for i in 0..<m { p[i] = SIMD2(Float.random(in: -1024...1024, using: &g), Float.random(in: -1024...1024, using: &g)) }
    try run("quotient", fast, [pairs, answers], 0, m)
    let a = answers.contents().bindMemory(to: SIMD4<UInt32>.self, capacity: m)
    var product = 0, right = 0, precise = 0, own = 0
    for i in 0..<m {
        let true_ = (p[i].x / p[i].y).bitPattern
        if a[i].x == (p[i].x * Float(bitPattern: a[i].w)).bitPattern { product += 1 }
        if a[i].x == true_ { right += 1 }
        if a[i].z == true_ { precise += 1 }
        if a[i].y == a[i].x { own += 1 }
    }
    text += "fast \(fast): of \(m) quotients \(product) are the product with the reciprocal rounded, \(right) the nearest single, \(precise) of the precise ones are, \(own) the same written as a product\n"
}
try text.write(toFile: to + "/recip.txt", atomically: true, encoding: .utf8)
print(text)
