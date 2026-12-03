// raise PID : bring that app's first window to the front (AX).
import ApplicationServices
let a = CommandLine.arguments
let app = AXUIElementCreateApplication(pid_t(a[1])!)
AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
var wins: CFTypeRef?
AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &wins)
guard let w = (wins as? [AXUIElement])?.first else { print("no window"); exit(1) }
print(AXUIElementPerformAction(w, kAXRaiseAction as CFString) == .success)
