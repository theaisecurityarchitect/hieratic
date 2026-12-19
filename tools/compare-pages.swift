// Development only: compares the pages of PDF files with pictures kept
// from an earlier run, on macOS.
//
//   swift tools/compare-pages.swift kept-dir diff-dir file.pdf [more.pdf ...]
//   swift tools/compare-pages.swift --keep kept-dir diff-dir file.pdf ...
//
// Pages are drawn small, 48 dots to the inch: enough to see a line that
// moved or a colour that changed, and small enough to keep. Two pages are
// taken for different when the mean of a square of 4 by 4 dots differs by
// more than a tenth of the way from black to white. For each such page a
// picture is written with the kept page, the new one, and the new one with
// the squares in red.
import AppKit
import PDFKit

var args = Array(CommandLine.arguments.dropFirst())
let keep = args.first == "--keep"
if keep { args.removeFirst() }
guard args.count >= 3 else {
    FileHandle.standardError.write(Data("usage: compare-pages [--keep] kept-dir diff-dir file.pdf ...\n".utf8))
    exit(2)
}
let kept = URL(fileURLWithPath: args[0]), diffs = URL(fileURLWithPath: args[1])
let files = FileManager.default

struct Dots: Equatable {
    var w: Int, h: Int
    /// Red, green, blue and one unused, row by row from the top.
    var data: [UInt8]

    init(w: Int, h: Int, draw: (CGContext) -> Void) {
        self.w = w
        self.h = h
        var bytes = [UInt8](repeating: 255, count: w * h * 4)
        bytes.withUnsafeMutableBytes { raw in
            let ctx = CGContext(
                data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
            draw(ctx)
        }
        data = bytes
    }

    init(page: PDFPage) {
        let box = page.bounds(for: .mediaBox), scale: CGFloat = 48.0 / 72.0
        self.init(w: max(1, Int(box.width * scale)), h: max(1, Int(box.height * scale))) { ctx in
            ctx.scaleBy(x: scale, y: scale)
            page.draw(with: .mediaBox, to: ctx)
        }
        // Few shades of each colour are enough, and pack far better.
        for i in data.indices { data[i] = UInt8((Int(data[i]) + 8) / 17 * 17) }
    }

    init?(file: URL) {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { return nil }
        self.init(w: image.width, h: image.height) { ctx in
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
    }

    func write(to file: URL) -> Bool {
        var bytes = data
        let image = bytes.withUnsafeMutableBytes { raw in
            CGContext(
                data: raw.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)?.makeImage()
        }
        guard let image,
            let out = CGImageDestinationCreateWithURL(file as CFURL, "public.png" as CFString, 1, nil)
        else { return false }
        CGImageDestinationAddImage(out, image, nil)
        return CGImageDestinationFinalize(out)
    }
}

/// The squares in which two pages of the same size differ.
func squares(_ a: Dots, _ b: Dots) -> [(Int, Int)] {
    let side = 4
    var out: [(Int, Int)] = []
    for top in stride(from: 0, to: a.h, by: side) {
        for left in stride(from: 0, to: a.w, by: side) {
            var sums = [0, 0, 0], count = 0
            for y in top..<min(top + side, a.h) {
                for x in left..<min(left + side, a.w) {
                    count += 1
                    for c in 0..<3 {
                        let i = (y * a.w + x) * 4 + c
                        sums[c] += Int(a.data[i]) - Int(b.data[i])
                    }
                }
            }
            if sums.contains(where: { abs($0) * 10 > 255 * count }) { out.append((left, top)) }
        }
    }
    return out
}

var different = 0, pages = 0
for path in args.dropFirst(2) {
    let file = URL(fileURLWithPath: path), name = file.deletingPathExtension().lastPathComponent
    guard let doc = PDFDocument(url: file), doc.pageCount > 0 else {
        print("UNREADABLE \(path)")
        different += 1
        continue
    }
    /// The kept pictures of this document, by the number at their end.
    let old = ((try? files.contentsOfDirectory(atPath: kept.path)) ?? []).filter {
        guard $0.hasPrefix(name + "-"), $0.hasSuffix(".png") else { return false }
        return Int($0.dropFirst(name.count + 1).dropLast(4)) != nil
    }
    if keep {
        for o in old { try? files.removeItem(at: kept.appendingPathComponent(o)) }
    } else if old.count != doc.pageCount {
        print("DIFFERENT  \(name): \(doc.pageCount) page(s), kept are \(old.count)")
        different += 1
    }
    for i in 0..<doc.pageCount {
        guard let page = doc.page(at: i) else { continue }
        pages += 1
        let new = Dots(page: page), place = kept.appendingPathComponent("\(name)-\(i + 1).png")
        if keep {
            if !new.write(to: place) {
                print("cannot write \(place.path)")
                exit(1)
            }
            continue
        }
        guard let before = Dots(file: place) else { continue }
        if before.w != new.w || before.h != new.h {
            print("DIFFERENT  \(name), page \(i + 1): another size")
            different += 1
            continue
        }
        let found = squares(before, new)
        if found.isEmpty { continue }
        different += 1
        var marked = new
        for (left, top) in found {
            for y in top..<min(top + 4, new.h) {
                for x in left..<min(left + 4, new.w) {
                    let at = (y * new.w + x) * 4
                    marked.data[at] = 255
                    marked.data[at + 1] /= 2
                    marked.data[at + 2] /= 2
                }
            }
        }
        var side = Dots(w: new.w * 3, h: new.h) { _ in }
        for (n, part) in [before, new, marked].enumerated() {
            for y in 0..<new.h {
                let from = y * new.w * 4, to = (y * side.w + n * new.w) * 4
                side.data.replaceSubrange(to..<to + new.w * 4, with: part.data[from..<from + new.w * 4])
            }
        }
        let out = diffs.appendingPathComponent("\(name)-\(i + 1).png")
        _ = side.write(to: out)
        print("DIFFERENT  \(name), page \(i + 1): \(found.count) square(s), see \(out.path)")
    }
}
print(keep ? "\(pages) page(s) kept" : "\(pages) page(s), \(different) difference(s)")
exit(different == 0 ? 0 : 1)
