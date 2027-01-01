// ax trusted | ax <bundle id 或进程号> tree | press <名字里含的字> [秒] | click <x> <y>
// 走系统的辅助功能接口看 Drifting 的窗口：列出读屏看得到的东西，按名字按一个控件，或在屏幕坐标上真的点一下。
import AppKit
import ApplicationServices

let args = Array(CommandLine.arguments.dropFirst())
func fail(_ said: String) -> Never { FileHandle.standardError.write((said + "\n").data(using: .utf8)!); exit(1) }
if args.first == "trusted" { print(AXIsProcessTrusted()); exit(0) }
guard args.count >= 2 else { fail("usage") }
let pid: pid_t
if let n = Int32(args[0]) { pid = n } else {
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: args[0]).min(by: { $0.processIdentifier < $1.processIdentifier }) else { fail("not running") }
    pid = app.processIdentifier
}
let app = AXUIElementCreateApplication(pid)
func value(_ e: AXUIElement, _ name: String) -> CFTypeRef? {
    var v: CFTypeRef?
    return AXUIElementCopyAttributeValue(e, name as CFString, &v) == .success ? v : nil
}
func text(_ e: AXUIElement, _ name: String) -> String { value(e, name).map { "\($0)" } ?? "" }
func names(_ e: AXUIElement) -> String { ["AXTitle", "AXDescription", "AXValue"].map { text(e, $0) }.filter { !$0.isEmpty }.joined(separator: " | ") }
func walk(_ e: AXUIElement, _ depth: Int, _ see: (AXUIElement, Int) -> Bool) -> Bool {
    if see(e, depth) { return true }
    guard depth < 40, let kids = value(e, "AXChildren") as? [AXUIElement] else { return false }
    return kids.contains { walk($0, depth + 1, see) }
}
func frame(_ e: AXUIElement) -> CGRect {
    var at = CGPoint.zero, size = CGSize.zero
    if let p = value(e, "AXPosition") { AXValueGetValue(p as! AXValue, .cgPoint, &at) }
    if let s = value(e, "AXSize") { AXValueGetValue(s as! AXValue, .cgSize, &size) }
    return CGRect(origin: at, size: size)
}
// 屏幕锁着时系统把 App 自己当窗口交出来
func windows() -> [AXUIElement] { (value(app, "AXWindows") as? [AXUIElement] ?? []).filter { text($0, "AXRole") == "AXWindow" } }
switch args[1] {
case "tree":
    // 第一次问，窗口才开始准备要说的东西
    for w in windows() { _ = walk(w, 0) { _, _ in false } }
    Thread.sleep(forTimeInterval: 1.5)
    for w in windows() {
        _ = walk(w, 0) { e, depth in
            let f = frame(e)
            print(String(repeating: " ", count: depth) + text(e, "AXRole") + " «" + names(e).prefix(80) + "» \(Int(f.minX)),\(Int(f.minY)) \(Int(f.width))x\(Int(f.height))")
            return false
        }
    }
case "press":
    guard args.count > 2 else { fail("press what") }
    let until = Date().addingTimeInterval(args.count > 3 ? Double(args[3])! : 10)
    repeat {
        // 对话框画在最后：同名的按最后一个。窗口外面的按不着（App 把「按下」当成在它中央点一下）
        var found: AXUIElement?
        for w in windows() {
            let shown = frame(w)
            _ = walk(w, 0) { e, _ in
                let own = frame(e)
                guard shown.contains(CGPoint(x: own.midX, y: own.midY)) else { return false }
                var actions: CFArray?
                if names(e).contains(args[2]), AXUIElementCopyActionNames(e, &actions) == .success, (actions as? [String])?.contains("AXPress") == true { found = e }
                return false
            }
        }
        if let found, AXUIElementPerformAction(found, "AXPress" as CFString) == .success {
            print("pressed: " + text(found, "AXRole") + " " + names(found)); exit(0)
        }
        Thread.sleep(forTimeInterval: 0.5)
    } while Date() < until
    fail("not found: " + args[2])
case "click":
    guard args.count > 3, let x = Double(args[2]), let y = Double(args[3]) else { fail("click where") }
    NSRunningApplication(processIdentifier: pid)?.activate()
    let at = CGPoint(x: x, y: y)
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: .left)?.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.15)
    }
    print("clicked \(Int(x)),\(Int(y))")
default: fail("what")
}
