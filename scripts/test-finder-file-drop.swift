import AppKit
import ApplicationServices
import Foundation

let pid = pid_t(CommandLine.arguments[1])!
let root = URL(fileURLWithPath: CommandLine.arguments[2])
let target = root.appendingPathComponent("drag-destination")
let rowReceipt = root.appendingPathComponent("drag-row.position")
func fail(_ s:String)->Never {FileHandle.standardError.write(Data((s+"\n").utf8));exit(1)}
guard AXIsProcessTrusted() else {fail("Accessibility access is unavailable")}

let desk=CGDisplayBounds(CGMainDisplayID())
let finderX=desk.maxX-410
func windowOrigin()->CGPoint? {
 let rows=CGWindowListCopyWindowInfo([.optionOnScreenOnly,.excludeDesktopElements],kCGNullWindowID) as? [[String:Any]] ?? []
 for row in rows {
  guard (row[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
        (row[kCGWindowLayer as String] as? NSNumber)?.intValue == 0,
        let bounds=row[kCGWindowBounds as String] as? [String:Any],let width = bounds["Width"] as? NSNumber,width.intValue>400,
        let x=bounds["X"] as? NSNumber,let y=bounds["Y"] as? NSNumber else {continue}
  return CGPoint(x:x.doubleValue,y:y.doubleValue)
 }
 return nil
}
let deadline=Date().addingTimeInterval(15)
while Date()<deadline && windowOrigin()==nil {usleep(100000)}
guard windowOrigin() != nil else {fail("No isolated desktop window")}
let finderScript="""
tell application "Finder"
 set probeWindow to make new Finder window
 set target of probeWindow to (POSIX file "\(target.path)" as alias)
 set bounds of probeWindow to {\(Int(finderX)), 50, \(Int(desk.maxX-10)), 490}
 return (id of probeWindow) as text
end tell
"""
func script(_ source:String)->String? {
 let proc=Process(); proc.executableURL=URL(fileURLWithPath:"/usr/bin/osascript");proc.arguments=["-e",source]
 let stdout=Pipe(),stderr=Pipe();proc.standardOutput=stdout;proc.standardError=stderr
 do{try proc.run();proc.waitUntilExit()}catch{return nil}
 guard proc.terminationStatus==0 else {print(String(decoding:stderr.fileHandleForReading.readDataToEndOfFile(),as:UTF8.self));return nil}
 return String(decoding:stdout.fileHandleForReading.readDataToEndOfFile(),as:UTF8.self).trimmingCharacters(in:.whitespacesAndNewlines)

}
guard let finderID=script(finderScript),Int(finderID) != nil else {fail("Could not open dedicated Finder folder")}
func runDrag()->Bool {
 _=NSRunningApplication(processIdentifier:pid)?.activate(options:[])
 Thread.sleep(forTimeInterval:0.9)
 guard let actual=windowOrigin() else {return false}
 let end=Date().addingTimeInterval(12)
 var text: String?
 while Date()<end {
  if let raw=try? String(contentsOf:rowReceipt, encoding:.utf8),raw.contains(" "){text=raw;break}
  usleep(100000)
 }
 guard let xy=text?.split(separator:" ").compactMap({Double($0)}),xy.count==2 else {print("No real SFTP row bounds");return false}
 let start=CGPoint(x:actual.x+xy[0], y:actual.y+xy[1])
 let finish=CGPoint(x:desk.maxX-95,y:300)
 print("Source and receiver positions resolved; dragging one file")
 func mouse(_ type:CGEventType,_ at:CGPoint,_ dx:CGFloat=0,_ dy:CGFloat=0){
  let event=CGEvent(mouseEventSource:nil,mouseType:type,mouseCursorPosition:at,mouseButton:.left)!
  event.setIntegerValueField(.mouseEventClickState,value:1)
  event.setDoubleValueField(.mouseEventDeltaX,value:dx);event.setDoubleValueField(.mouseEventDeltaY,value:dy)
  event.flags = [.maskAlternate]
  event.post(tap:.cghidEventTap)
 }
 mouse(.mouseMoved,start); usleep(180000)
 mouse(.leftMouseDown,start); usleep(200000)
 let n=75
 for i in 1...n {
   let dx=(finish.x-start.x)/Double(n),dy=(finish.y-start.y)/Double(n)
   mouse(.leftMouseDragged,CGPoint(x:start.x+Double(i)*dx,y:start.y+Double(i)*dy),dx,dy);usleep(23000)
 }
 usleep(450000); mouse(.leftMouseUp,finish)
 let receipt=target.appendingPathComponent("drag-receipt.txt")
 let end2=Date().addingTimeInterval(8)
 while Date()<end2 {
  if (try? Data(contentsOf:receipt))==Data("Netcatty native Finder drag\n".utf8){return true}
  usleep(100000)
 }
 return false
}
let passed=runDrag()
_ = script("tell application \"Finder\" to close window id "+finderID)
if !passed{fail("Finder did not receive the test file")}
print("Finder received the original file bytes")
