import Foundation
import CoreGraphics
import CoreText
import ImageIO
import UniformTypeIdentifiers
import AppKit

// Netcatty GPUI visual-verifier helper:
//   list [--owner <sub >]
//   find --owner <sub > [--title <sub >] [--index <n>]
//   resize --pid <pid> [--title <sub >] --width <w> --height <h> [--x <x> --y <y>]
//   crop --in <in.png> --out <out.png> --x <x> --y <y> --w <w> --h <h>
//   side-by-side --left <a.png> --right <b.png> --out <out.png>
//                [--left-label <str>] [--right-label <str>] [--gap <px>] [--diff <diff.png>]
//   click --x <x> --y <y> [--double]
//   key --keycode <code > [--cmd] [--shift] [--alt] [--ctrl]

struct WinInfo: Codable {
    let wid: UInt32
    let pid: Int32
    let owner: String
    let title: String
    let x: Int
    let y: Int
    let w: Int
    let h: Int
    let layer: Int
    let alpha: Double
}

func stderrPrint(_ msg: String) {
    FileHandle.standardError.write((msg + "\n").data(using: .utf8)!)
}

func argValue(_ args: [String], _ flag: String) -> String? {
    guard let idx = args.firstIndex(of: flag), idx + 1 < args.count else { return nil }
    return args[idx + 1]
}

func hasFlag(_ args: [String], _ flag: String) -> Bool {
    args.contains(flag)
}

func queryWindows(ownerFilter: String?, titleFilter: String?, pidFilter: Int32? = nil, includeOffscreen: Bool = false) -> [WinInfo] {
    let options: CGWindowListOption = includeOffscreen ? [.optionAll, .excludeDesktopElements] : [.optionOnScreenOnly, .excludeDesktopElements]
    guard let rawList = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] else {
        return []
    }
    var result: [WinInfo] = []
    for entry in rawList {
        let layer = (entry[kCGWindowLayer as String] as? Int) ?? 0
        if layer != 0 { continue }
        let owner = (entry[kCGWindowOwnerName as String] as? String) ?? ""
        let title = (entry[kCGWindowName as String] as? String) ?? ""
        let wid = (entry[kCGWindowNumber as String] as? UInt32) ?? 0
        let pid = (entry[kCGWindowOwnerPID as String] as? Int32) ?? 0
        let alpha = (entry[kCGWindowAlpha as String] as? Double) ?? 1.0
        guard let boundsDict = entry[kCGWindowBounds as String] as? [String: Any],
              let rect = CGRect(dictionaryRepresentation: boundsDict as CFDictionary) else {
            continue
        }
        if rect.width < 50 || rect.height < 50 { continue }
        if let pf = pidFilter, pid != pf { continue }
        if let f = ownerFilter, !owner.localizedCaseInsensitiveContains(f) { continue }
        if let tf = titleFilter, !title.localizedCaseInsensitiveContains(tf) { continue }
        result.append(WinInfo(
            wid: wid,
            pid: pid,
            owner: owner,
            title: title,
            x: Int(rect.origin.x.rounded()),
            y: Int(rect.origin.y.rounded()),
            w: Int(rect.size.width.rounded()),
            h: Int(rect.size.height.rounded()),
            layer: layer,
            alpha: alpha
        ))
    }
    return result
}

func loadPNG(_ path: String) -> CGImage? {
    let url = URL(fileURLWithPath: path)
    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
    return CGImageSourceCreateImageAtIndex(src, 0, nil)
}

func savePNG(_ image: CGImage, to path: String) -> Bool {
    let url = URL(fileURLWithPath: path)
    let dir = url.deletingLastPathComponent()
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    guard let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        return false
    }
    CGImageDestinationAddImage(dest, image, nil)
    return CGImageDestinationFinalize(dest)
}

func drawLabel(ctx: CGContext, text: String, x: CGFloat, y: CGFloat, width: CGFloat, height: CGFloat) {
    let font = CTFontCreateWithName("HelveticaNeue-Medium" as CFString, 26, nil)
    let attrs: [NSAttributedString.Key: Any] = [
        .font: font,
        .foregroundColor: CGColor(red: 0.94, green: 0.95, blue: 0.98, alpha: 1.0)
    ]
    let attrStr = NSAttributedString(string: text, attributes: attrs)
    let line = CTLineCreateWithAttributedString(attrStr)
    let bounds = CTLineGetBoundsWithOptions(line, [])
    let tx = x + max(16, (width - bounds.width) / 2.0)
    let ty = y + (height - bounds.height) / 2.0 - bounds.origin.y
    ctx.saveGState()
    ctx.textPosition = CGPoint(x: tx, y: ty)
    CTLineDraw(line, ctx)
    ctx.restoreGState()
}

func resizeWindow(pid: Int32, titleFilter: String?, width: CGFloat, height: CGFloat, x: CGFloat?, y: CGFloat?) -> Bool {
    let appElem = AXUIElementCreateApplication(pid)
    var value: AnyObject?
    let err = AXUIElementCopyAttributeValue(appElem, kAXWindowsAttribute as CFString, &value)
    guard err == .success, let windows = value as? [AXUIElement], !windows.isEmpty else {
        stderrPrint("AXUIElementCopyAttributeValue(kAXWindowsAttribute) failed (err=\(err.rawValue)). Check Accessibility permission.")
        return false
    }

    var target: AXUIElement? = nil
    if let tf = titleFilter, !tf.isEmpty {
        for w in windows {
            var tVal: AnyObject?
            AXUIElementCopyAttributeValue(w, kAXTitleAttribute as CFString, &tVal)
            let tStr = (tVal as? String) ?? ""
            if tStr.localizedCaseInsensitiveContains(tf) {
                target = w
                break
            }
        }
    }
    if target == nil {
        target = windows.first
    }
    guard let win = target else { return false }

    if let px = x, let py = y {
        var pt = CGPoint(x: px, y: py)
        if let posVal = AXValueCreate(.cgPoint, &pt) {
            AXUIElementSetAttributeValue(win, kAXPositionAttribute as CFString, posVal)
        }
    }
    var sz = CGSize(width: width, height: height)
    if let szVal = AXValueCreate(.cgSize, &sz) {
        let sErr = AXUIElementSetAttributeValue(win, kAXSizeAttribute as CFString, szVal)
        if sErr != .success {
            stderrPrint("AXUIElementSetAttributeValue(kAXSizeAttribute) failed (err=\(sErr.rawValue))")
            return false
        }
    }
    AXUIElementSetAttributeValue(win, kAXMainAttribute as CFString, kCFBooleanTrue)
    AXUIElementPerformAction(win, kAXRaiseAction as CFString)
    if let app = NSRunningApplication(processIdentifier: pid) {
        app.activate()
    }
    return true
}

func computeDiffAndSave(left: CGImage, right: CGImage, outPath: String) -> (mae: Double, pctOver10: Double)? {
    let w = min(left.width, right.width)
    let h = min(left.height, right.height)
    guard w > 0, h > 0 else { return nil }
    let bpp = 4
    let bpr = w * bpp
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue

    var bufA = [UInt8](repeating: 0, count: h * bpr)
    var bufB = [UInt8](repeating: 0, count: h * bpr)
    var bufD = [UInt8](repeating: 0, count: h * bpr)

    guard let ctxA = CGContext(data: &bufA, width: w, height: h, bitsPerComponent: 8, bytesPerRow: bpr, space: colorSpace, bitmapInfo: bitmapInfo),
          let ctxB = CGContext(data: &bufB, width: w, height: h, bitsPerComponent: 8, bytesPerRow: bpr, space: colorSpace, bitmapInfo: bitmapInfo) else {
        return nil
    }
    ctxA.draw(left, in: CGRect(x: 0, y: 0, width: w, height: h))
    ctxB.draw(right, in: CGRect(x: 0, y: 0, width: w, height: h))

    var sumAbs: Double = 0
    var diffPixels: Int = 0
    let totalPixels = w * h

    for i in stride(from: 0, to: totalPixels * 4, by: 4) {
        let dr = abs(Int(bufA[i]) - Int(bufB[i]))
        let dg = abs(Int(bufA[i + 1]) - Int(bufB[i + 1]))
        let db = abs(Int(bufA[i + 2]) - Int(bufB[i + 2]))
        let m = max(dr, max(dg, db))
        sumAbs += Double(dr + dg + db) / 3.0
        if m > 10 {
            diffPixels += 1
            bufD[i] = UInt8(min(255, m * 3))
            bufD[i + 1] = 30
            bufD[i + 2] = 90
            bufD[i + 3] = 255
        } else {
            // dimmed grayscale background of right image
            let lum = UInt8((Int(bufB[i]) + Int(bufB[i + 1]) + Int(bufB[i + 2])) / 9)
            bufD[i] = lum
            bufD[i + 1] = lum
            bufD[i + 2] = lum
            bufD[i + 3] = 255
        }
    }

    if let ctxD = CGContext(data: &bufD, width: w, height: h, bitsPerComponent: 8, bytesPerRow: bpr, space: colorSpace, bitmapInfo: bitmapInfo),
       let diffImg = ctxD.makeImage() {
        _ = savePNG(diffImg, to: outPath)
    }
    return (sumAbs / Double(totalPixels), Double(diffPixels) * 100.0 / Double(totalPixels))
}

func runSideBySide(_ args: [String]) -> Int32 {
    guard let leftPath = argValue(args, "--left"),
          let rightPath = argValue(args, "--right"),
          let outPath = argValue(args, "--out") else {
        stderrPrint("Usage: side-by-side --left <a.png> --right <b.png> --out <out.png> [--left-label <str>] [--right-label <str>] [--gap 16] [--diff <diff.png>]")
        return 2
    }
    guard let leftImg = loadPNG(leftPath) else {
        stderrPrint("Failed to load left image: \(leftPath)")
        return 1
    }
    guard let rightImg = loadPNG(rightPath) else {
        stderrPrint("Failed to load right image: \(rightPath)")
        return 1
    }

    let leftLabel = argValue(args, "--left-label") ?? "Electron Baseline"
    let rightLabel = argValue(args, "--right-label") ?? "GPUI Rewrite"
    let gap = Int(argValue(args, "--gap") ?? "20") ?? 20
    let headerH = 56
    let pad = 20

    let maxH = max(leftImg.height, rightImg.height)
    let outW = pad + leftImg.width + gap + rightImg.width + pad
    let outH = pad + headerH + maxH + pad

    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
    guard let ctx = CGContext(data: nil, width: outW, height: outH, bitsPerComponent: 8, bytesPerRow: outW * 4, space: colorSpace, bitmapInfo: bitmapInfo) else {
        stderrPrint("Failed to allocate CGContext")
        return 1
    }

    // Dark neutral canvas background
    ctx.setFillColor(CGColor(red: 0.08, green: 0.09, blue: 0.11, alpha: 1.0))
    ctx.fill(CGRect(x: 0, y: 0, width: outW, height: outH))

    // Labels at top (CGContext origin is bottom-left)
    let labelY = CGFloat(outH - pad - headerH)
    ctx.setFillColor(CGColor(red: 0.13, green: 0.15, blue: 0.19, alpha: 1.0))
    ctx.fill(CGRect(x: CGFloat(pad), y: labelY + 6, width: CGFloat(leftImg.width), height: CGFloat(headerH - 12)))
    ctx.fill(CGRect(x: CGFloat(pad + leftImg.width + gap), y: labelY + 6, width: CGFloat(rightImg.width), height: CGFloat(headerH - 12)))

    drawLabel(ctx: ctx, text: "\(leftLabel) (\(leftImg.width)x\(leftImg.height))", x: CGFloat(pad), y: labelY + 6, width: CGFloat(leftImg.width), height: CGFloat(headerH - 12))
    drawLabel(ctx: ctx, text: "\(rightLabel) (\(rightImg.width)x\(rightImg.height))", x: CGFloat(pad + leftImg.width + gap), y: labelY + 6, width: CGFloat(rightImg.width), height: CGFloat(headerH - 12))

    // Draw images top-aligned below header
    let leftY = CGFloat(pad + (maxH - leftImg.height))
    let rightY = CGFloat(pad + (maxH - rightImg.height))
    ctx.draw(leftImg, in: CGRect(x: CGFloat(pad), y: leftY, width: CGFloat(leftImg.width), height: CGFloat(leftImg.height)))
    ctx.draw(rightImg, in: CGRect(x: CGFloat(pad + leftImg.width + gap), y: rightY, width: CGFloat(rightImg.width), height: CGFloat(rightImg.height)))

    guard let outImg = ctx.makeImage(), savePNG(outImg, to: outPath) else {
        stderrPrint("Failed to write output PNG: \(outPath)")
        return 1
    }

    var summary = "Wrote \(outPath) (\(outW)x\(outH))"
    if let diffPath = argValue(args, "--diff") {
        if let stats = computeDiffAndSave(left: leftImg, right: rightImg, outPath: diffPath) {
            summary += String(format: " | diff=%@ MAE=%.2f mismatch(>10)=%.2f%%", diffPath, stats.mae, stats.pctOver10)
        }
    }
    print(summary)
    return 0
}

func runCrop(_ args: [String]) -> Int32 {
    guard let inPath = argValue(args, "--in"),
          let outPath = argValue(args, "--out"),
          let x = Double(argValue(args, "--x") ?? ""),
          let y = Double(argValue(args, "--y") ?? ""),
          let w = Double(argValue(args, "--w") ?? ""),
          let h = Double(argValue(args, "--h") ?? "") else {
        stderrPrint("Usage: crop --in <in.png> --out <out.png> --x <x> --y <y> --w <w> --h <h>")
        return 2
    }
    guard let img = loadPNG(inPath) else {
        stderrPrint("Failed to load \(inPath)")
        return 1
    }
    let rect = CGRect(x: x, y: y, width: w, height: h).intersection(CGRect(x: 0, y: 0, width: img.width, height: img.height))
    guard !rect.isEmpty, let cropped = img.cropping(to: rect) else {
        stderrPrint("Crop rect empty or invalid")
        return 1
    }
    if !savePNG(cropped, to: outPath) {
        stderrPrint("Failed to write \(outPath)")
        return 1
    }
    print("Cropped \(outPath) (\(cropped.width)x\(cropped.height))")
    return 0
}

func runClick(_ args: [String]) -> Int32 {
    guard let x = Double(argValue(args, "--x") ?? ""),
          let y = Double(argValue(args, "--y") ?? "") else {
        stderrPrint("Usage: click --x <x> --y <y> [--double] [--right]")
        return 2
    }
    let pt = CGPoint(x: x, y: y)
    let isRight = hasFlag(args, "--right")
    let downType: CGEventType = isRight ? .rightMouseDown : .leftMouseDown
    let upType: CGEventType = isRight ? .rightMouseUp : .leftMouseUp
    let btn: CGMouseButton = isRight ? .right : .left
    let clicks = hasFlag(args, "--double") ? 2 : 1
    for c in 1...clicks {
        let down = CGEvent(mouseEventSource: nil, mouseType: downType, mouseCursorPosition: pt, mouseButton: btn)
        let up = CGEvent(mouseEventSource: nil, mouseType: upType, mouseCursorPosition: pt, mouseButton: btn)
        down?.setIntegerValueField(.mouseEventClickState, value: Int64(c))
        up?.setIntegerValueField(.mouseEventClickState, value: Int64(c))
        down?.post(tap: .cghidEventTap)
        usleep(30_000)
        up?.post(tap: .cghidEventTap)
        usleep(40_000)
    }
    return 0
}

func asciiKeycode(_ ch: Character) -> (UInt16, Bool)? {
    switch ch {
    case "a": return (0, false); case "A": return (0, true)
    case "s": return (1, false); case "S": return (1, true)
    case "d": return (2, false); case "D": return (2, true)
    case "f": return (3, false); case "F": return (3, true)
    case "h": return (4, false); case "H": return (4, true)
    case "g": return (5, false); case "G": return (5, true)
    case "z": return (6, false); case "Z": return (6, true)
    case "x": return (7, false); case "X": return (7, true)
    case "c": return (8, false); case "C": return (8, true)
    case "v": return (9, false); case "V": return (9, true)
    case "b": return (11, false); case "B": return (11, true)
    case "q": return (12, false); case "Q": return (12, true)
    case "w": return (13, false); case "W": return (13, true)
    case "e": return (14, false); case "E": return (14, true)
    case "r": return (15, false); case "R": return (15, true)
    case "y": return (16, false); case "Y": return (16, true)
    case "t": return (17, false); case "T": return (17, true)
    case "1": return (18, false); case "!": return (18, true)
    case "2": return (19, false); case "@": return (19, true)
    case "3": return (20, false); case "#": return (20, true)
    case "4": return (21, false); case "$": return (21, true)
    case "6": return (22, false); case "^": return (22, true)
    case "5": return (23, false); case "%": return (23, true)
    case "=": return (24, false); case "+": return (24, true)
    case "9": return (25, false); case "(": return (25, true)
    case "7": return (26, false); case "&": return (26, true)
    case "-": return (27, false); case "_": return (27, true)
    case "8": return (28, false); case "*": return (28, true)
    case "0": return (29, false); case ")": return (29, true)
    case "]": return (30, false); case "}": return (30, true)
    case "o": return (31, false); case "O": return (31, true)
    case "u": return (32, false); case "U": return (32, true)
    case "[": return (33, false); case "{": return (33, true)
    case "i": return (34, false); case "I": return (34, true)
    case "p": return (35, false); case "P": return (35, true)
    case "l": return (37, false); case "L": return (37, true)
    case "j": return (38, false); case "J": return (38, true)
    case "'": return (39, false); case "\"": return (39, true)
    case "k": return (40, false); case "K": return (40, true)
    case ";": return (41, false); case ":": return (41, true)
    case "\\": return (42, false); case "|": return (42, true)
    case ",": return (43, false); case "<": return (43, true)
    case "/": return (44, false); case "?": return (44, true)
    case "n": return (45, false); case "N": return (45, true)
    case "m": return (46, false); case "M": return (46, true)
    case ".": return (47, false); case ">": return (47, true)
    case " ": return (49, false)
    case "`": return (50, false); case "~": return (50, true)
    default: return nil
    }
}

func runType(_ args: [String]) -> Int32 {
    guard let text = argValue(args, "--text") else {
        stderrPrint("Usage: type --text <string>")
        return 2
    }
    for ch in text {
        if let (vk, shift) = asciiKeycode(ch) {
            let down = CGEvent(keyboardEventSource: nil, virtualKey: vk, keyDown: true)
            let up = CGEvent(keyboardEventSource: nil, virtualKey: vk, keyDown: false)
            let flags: CGEventFlags = shift ? .maskShift : []
            down?.flags = flags
            up?.flags = flags
            down?.post(tap: .cghidEventTap)
            usleep(16_000)
            up?.post(tap: .cghidEventTap)
            usleep(16_000)
        } else {
            for scalar in ch.unicodeScalars {
                var chars = Array(String(scalar).utf16)
                let down = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: true)
                let up = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: false)
                down?.flags = []
                up?.flags = []
                down?.keyboardSetUnicodeString(stringLength: chars.count, unicodeString: &chars)
                up?.keyboardSetUnicodeString(stringLength: chars.count, unicodeString: &chars)
                down?.post(tap: .cghidEventTap)
                usleep(16_000)
                up?.post(tap: .cghidEventTap)
                usleep(16_000)
            }
        }
    }
    return 0
}

func runScroll(_ args: [String]) -> Int32 {
    guard let x = Double(argValue(args, "--x") ?? ""),
          let y = Double(argValue(args, "--y") ?? ""),
          let dy = Int32(argValue(args, "--dy") ?? "") else {
        stderrPrint("Usage: scroll --x <x> --y <y> --dy <pixels> [--steps <n>]")
        return 2
    }
    let steps = max(1, Int(argValue(args, "--steps") ?? "1") ?? 1)
    let pt = CGPoint(x: x, y: y)
    let move = CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: pt, mouseButton: .left)
    move?.post(tap: .cghidEventTap)
    usleep(30_000)
    for _ in 0..<steps {
        let ev = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: dy, wheel2: 0, wheel3: 0)
        ev?.location = pt
        ev?.post(tap: .cghidEventTap)
        usleep(25_000)
    }
    return 0
}

func runKey(_ args: [String]) -> Int32 {
    guard let code = UInt16(argValue(args, "--keycode") ?? "") else {
        stderrPrint("Usage: key --keycode <u16> [--cmd] [--shift] [--alt] [--ctrl]")
        return 2
    }
    var flags: CGEventFlags = []
    if hasFlag(args, "--cmd") { flags.insert(.maskCommand) }
    if hasFlag(args, "--shift") { flags.insert(.maskShift) }
    if hasFlag(args, "--alt") { flags.insert(.maskAlternate) }
    if hasFlag(args, "--ctrl") { flags.insert(.maskControl) }
    let down = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: true)
    let up = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: false)
    down?.flags = flags
    up?.flags = flags
    down?.post(tap: .cghidEventTap)
    usleep(30_000)
    up?.post(tap: .cghidEventTap)
    return 0
}

func axRect(_ elem: AXUIElement) -> [String: Double]? {
    var posVal: AnyObject?
    var szVal: AnyObject?
    guard AXUIElementCopyAttributeValue(elem, kAXPositionAttribute as CFString, &posVal) == .success,
          AXUIElementCopyAttributeValue(elem, kAXSizeAttribute as CFString, &szVal) == .success,
          let pv = posVal, let sv = szVal else { return nil }
    var pt = CGPoint.zero
    var sz = CGSize.zero
    AXValueGetValue(pv as! AXValue, .cgPoint, &pt)
    AXValueGetValue(sv as! AXValue, .cgSize, &sz)
    return ["x": Double(pt.x), "y": Double(pt.y), "w": Double(sz.width), "h": Double(sz.height)]
}

func runAxInspect(_ args: [String]) -> Int32 {
    guard let pid = Int32(argValue(args, "--pid") ?? "") else {
        stderrPrint("Usage: ax-inspect --pid <pid>")
        return 2
    }
    let appElem = AXUIElementCreateApplication(pid)
    var value: AnyObject?
    let err = AXUIElementCopyAttributeValue(appElem, kAXWindowsAttribute as CFString, &value)
    guard err == .success, let windows = value as? [AXUIElement] else {
        stderrPrint("AX windows query failed: \(err.rawValue)")
        return 1
    }
    var out: [[String: Any]] = []
    for (idx, w) in windows.enumerated() {
        var tVal: AnyObject?
        AXUIElementCopyAttributeValue(w, kAXTitleAttribute as CFString, &tVal)
        let title = (tVal as? String) ?? ""
        let frame = axRect(w) ?? [:]
        let wx = frame["x"] ?? 0
        let wy = frame["y"] ?? 0
        var buttons: [String: Any] = [:]
        for (name, attr) in [
            ("close", kAXCloseButtonAttribute as String),
            ("minimize", kAXMinimizeButtonAttribute as String),
            ("zoom", kAXZoomButtonAttribute as String),
            ("fullscreen", kAXFullScreenButtonAttribute as String)
        ] {
            var bVal: AnyObject?
            if AXUIElementCopyAttributeValue(w, attr as CFString, &bVal) == .success,
               let bElem = bVal,
               let r = axRect(bElem as! AXUIElement) {
                buttons[name] = [
                    "relX": (r["x"] ?? 0) - wx,
                    "relY": (r["y"] ?? 0) - wy,
                    "w": r["w"] ?? 0,
                    "h": r["h"] ?? 0,
                    "rightEdge": ((r["x"] ?? 0) - wx) + (r["w"] ?? 0),
                    "bottomEdge": ((r["y"] ?? 0) - wy) + (r["h"] ?? 0),
                ]
            }
        }
        out.append([
            "index": idx,
            "title": title,
            "frame": frame,
            "trafficLights": buttons
        ])
    }
    if let data = try? JSONSerialization.data(withJSONObject: out, options: [.prettyPrinted]),
       let s = String(data: data, encoding: .utf8) {
        print(s)
    }
    return 0
}

let args = Array(CommandLine.arguments.dropFirst())
guard let cmd = args.first else {
    stderrPrint("Commands: list, find, resize, crop, side-by-side, click, key")
    exit(2)
}

switch cmd {
case "ax-inspect":
    exit(runAxInspect(args))
case "preflight":
    let screenOk = CGPreflightScreenCaptureAccess()
    let axOk = AXIsProcessTrusted()
    print("{\"screenCapture\":\(screenOk),\"accessibility\":\(axOk)}")
    exit((screenOk && axOk) ? 0 : 1)
case "list":
    let pf = argValue(args, "--pid").flatMap(Int32.init)
    let wins = queryWindows(ownerFilter: argValue(args, "--owner"), titleFilter: argValue(args, "--title"), pidFilter: pf, includeOffscreen: hasFlag(args, "--all"))
    let enc = JSONEncoder()
    enc.outputFormatting = [.prettyPrinted]
    if let data = try? enc.encode(wins), let s = String(data: data, encoding: .utf8) {
        print(s)
    }
case "find":
    let pf = argValue(args, "--pid").flatMap(Int32.init)
    let wins = queryWindows(ownerFilter: argValue(args, "--owner"), titleFilter: argValue(args, "--title"), pidFilter: pf, includeOffscreen: hasFlag(args, "--all"))
    let idx = Int(argValue(args, "--index") ?? "0") ?? 0
    guard idx >= 0 && idx < wins.count else {
        stderrPrint("No matching window found (matches=\(wins.count))")
        exit(1)
    }
    let enc = JSONEncoder()
    if let data = try? enc.encode(wins[idx]), let s = String(data: data, encoding: .utf8) {
        print(s)
    }
case "resize":
    guard let pid = Int32(argValue(args, "--pid") ?? ""),
          let w = Double(argValue(args, "--width") ?? ""),
          let h = Double(argValue(args, "--height") ?? "") else {
        stderrPrint("Usage: resize --pid <pid> [--title <sub >] --width <w> --height <h> [--x <x> --y <y>]")
        exit(2)
    }
    let x = argValue(args, "--x").flatMap(Double.init).map { CGFloat($0) }
    let y = argValue(args, "--y").flatMap(Double.init).map { CGFloat($0) }
    let ok = resizeWindow(pid: pid, titleFilter: argValue(args, "--title"), width: CGFloat(w), height: CGFloat(h), x: x, y: y)
    exit(ok ? 0 : 1)
case "crop":
    exit(runCrop(args))
case "side-by-side":
    exit(runSideBySide(args))
case "click":
    exit(runClick(args))
case "type":
    exit(runType(args))
case "scroll":
    exit(runScroll(args))
case "key":
    exit(runKey(args))
default:
    stderrPrint("Unknown command: \(cmd)")
    exit(2)
}
