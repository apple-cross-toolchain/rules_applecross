// thumb-files.swift GEN OUT : the pictures of pictures.py (GEN/list.txt) made smaller by CGImageSourceCreateThumbnailAtIndex, its pixels as they come, and what they are in the file's name
import Foundation
import CoreGraphics
import ImageIO
let gen = CommandLine.arguments[1], out = CommandLine.arguments[2]
for line in try! String(contentsOfFile: gen + "/list.txt", encoding: .utf8).split(separator: "\n") {
    let q = line.split(separator: " ").map(String.init), (half, name, side) = (q[0], q[1], Int(q[2])!)
    let s = CGImageSourceCreateWithData(try! Data(contentsOf: URL(fileURLWithPath: "\(gen)/\(half)/png/\(name).png")) as CFData, nil)!
    let r = CGImageSourceCreateThumbnailAtIndex(s, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: side] as CFDictionary)!
    try! FileManager.default.createDirectory(atPath: "\(out)/\(half)", withIntermediateDirectories: true)
    try! (r.dataProvider!.data! as Data).write(to: URL(fileURLWithPath: "\(out)/\(half)/\(name)-\(r.width)x\(r.height)-\(r.bitsPerPixel)-\(r.bytesPerRow)-\(r.bitmapInfo.rawValue).out"))
    if half == "first" { print(name, r.width, r.height, r.bitsPerPixel, r.bytesPerRow, r.bitmapInfo.rawValue) }
}
print("DONE")
