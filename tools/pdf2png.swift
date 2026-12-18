// Development only: renders the pages of a PDF as PNG pictures on macOS.
//
//   swift tools/pdf2png.swift file.pdf outdir [max-pages]
import AppKit
import PDFKit

let args = CommandLine.arguments
guard args.count >= 3, let doc = PDFDocument(url: URL(fileURLWithPath: args[1])) else {
    FileHandle.standardError.write("usage: pdf2png file.pdf outdir [max-pages]\n".data(using: .utf8)!)
    exit(2)
}
let maxPages = args.count > 3 ? Int(args[3]) ?? 20 : 20
let base = URL(fileURLWithPath: args[1]).deletingPathExtension().lastPathComponent
let scale: CGFloat = 1.6
for i in 0..<min(doc.pageCount, maxPages) {
    guard let page = doc.page(at: i) else { continue }
    let box = page.bounds(for: .mediaBox)
    let w = Int(box.width * scale), h = Int(box.height * scale)
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
        let ctx = NSGraphicsContext(bitmapImageRep: rep) else { continue }
    NSGraphicsContext.current = ctx
    ctx.cgContext.setFillColor(NSColor.white.cgColor)
    ctx.cgContext.fill(CGRect(x: 0, y: 0, width: w, height: h))
    ctx.cgContext.scaleBy(x: scale, y: scale)
    page.draw(with: .mediaBox, to: ctx.cgContext)
    ctx.flushGraphics()
    let out = URL(fileURLWithPath: args[2]).appendingPathComponent("\(base)-\(i + 1).png")
    try? rep.representation(using: .png, properties: [:])?.write(to: out)
}
print("\(doc.pageCount) page(s)")
