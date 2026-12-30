import AppKit
import ApplicationServices
import Foundation

let pid = pid_t(CommandLine.arguments[1])!
let folder = CommandLine.arguments[2]
let app = AXUIElementCreateApplication(pid)

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
        return nil
    }
    return value
}

struct Panel {
    var folderIsVisible = false
    var cancel: AXUIElement?
}

func inspect(_ element: AXUIElement, depth: Int, panel: inout Panel) {
    guard depth < 25 else { return }
    let properties = ["AXTitle", "AXValue", "AXDescription", "AXFilename", "AXURL"]
        .compactMap { attribute(element, $0) as? String }
    if properties.contains(where: { $0.contains(folder) }) {
        panel.folderIsVisible = true
    }
    if attribute(element, "AXRole") as? String == "AXButton",
       properties.contains(where: { ["Cancel", "取消", "キャンセル"].contains($0) }) {
        panel.cancel = element
    }
    for child in attribute(element, "AXChildren") as? [AXUIElement] ?? [] {
        inspect(child, depth: depth + 1, panel: &panel)
    }
}

guard AXIsProcessTrusted() else {
    FileHandle.standardError.write(Data("Accessibility permission required.\n".utf8))
    exit(1)
}
let deadline = Date().addingTimeInterval(30)
var sawCancel = false
while Date() < deadline {
    var panel = Panel()
    for window in attribute(app, "AXWindows") as? [AXUIElement] ?? [] {
        inspect(window, depth: 0, panel: &panel)
    }
    if let cancel = panel.cancel {
        sawCancel = true
        if panel.folderIsVisible,
           AXUIElementPerformAction(cancel, "AXPress" as CFString) == .success {
            print("The original folder was visible on open. Pressed Cancel in the isolated panel.")
            exit(0)
        }
    }
    Thread.sleep(forTimeInterval: 0.12)
}
print("Remembered folder unavailable. Isolated cancel control was visible: \(sawCancel)")
exit(2)
