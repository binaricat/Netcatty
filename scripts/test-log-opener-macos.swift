import Cocoa

// Report the exact document delivered by Launch Services to the test.
final class Probe: NSObject, NSApplicationDelegate {
    func application(_ sender: NSApplication, open urls: [URL]) {
        let root = Bundle.main.bundleURL.deletingLastPathComponent().resolvingSymlinksInPath()
        for url in urls where url.lastPathComponent == "日志 测试.txt" {
            let file = url.resolvingSymlinksInPath()
            guard file.path.hasPrefix(root.path + "/"),
                  let text = try? String(contentsOf: file, encoding: .utf8) else { continue }
            let receipt = file.deletingLastPathComponent().appendingPathComponent("received")
            try? (file.path + "\n" + text).write(to: receipt, atomically: true, encoding: .utf8)
        }
        NSApp.terminate(nil)
    }
}

let delegate = Probe()
let app = NSApplication.shared
app.delegate = delegate
DispatchQueue.main.asyncAfter(deadline: .now() + 8) { app.terminate(nil) }
app.run()
