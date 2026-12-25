import AppKit
import ObjectiveC
let args = CommandLine.arguments
let out = args[1]
try? FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)
for name in ["ISImageDescriptor", "ISIcon", "ISBundleIcon"] {
	guard out.hasSuffix("/sys"), let cls = NSClassFromString(name) else { continue }
	for c in [cls, object_getClass(cls)!] as [AnyClass] {
		var n: UInt32 = 0
		if let list = class_copyMethodList(c, &n) { print(name, (0..<Int(n)).map { NSStringFromSelector(method_getName(list[$0])) }.joined(separator: " ")) }
	}
}
func shoot(_ image: NSImage, _ size: Int, _ appearance: NSAppearance.Name, _ file: String) {
	let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
	rep.size = NSSize(width: size, height: size)
	NSAppearance(named: appearance)!.performAsCurrentDrawingAppearance {
		NSGraphicsContext.saveGraphicsState()
		NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
		image.draw(in: NSRect(x: 0, y: 0, width: size, height: size))
		NSGraphicsContext.restoreGraphicsState()
	}
	try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: file))
}
for path in args.dropFirst(2) {
	let name = URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
	let image = NSWorkspace.shared.icon(forFile: path)
	print(name, image.representations.map { "\(Int($0.size.width))" }.joined(separator: " "))
	for size in [512, 64, 32, 16] {
		shoot(image, size, .aqua, "\(out)/\(name)-\(size).png")
		if size == 512 { shoot(image, size, .darkAqua, "\(out)/\(name)-dark-\(size).png") }
	}
}
