import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  /// Height of the app's own top bar (`lib/ui/desktop/desktop_shell.dart`). The
  /// traffic lights are centered in it instead of in AppKit's default 28 pt
  /// title bar, so they line up with the logo and tabs.
  private let topBarHeight: CGFloat = 48
  /// Close button's left margin (the bar's own side padding) and the distance
  /// between buttons. The Flutter side leaves room for them
  /// (`macOsTrafficLightInset` in `window_chrome.dart`).
  private let trafficLightLeft: CGFloat = 18
  private let trafficLightSpacing: CGFloat = 20

  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    let windowFrame = self.frame
    self.contentViewController = flutterViewController
    self.setFrame(windowFrame, display: true)

    RegisterGeneratedPlugins(registry: flutterViewController)

    super.awakeFromNib()

    // AppKit puts the buttons back to their default place whenever it lays the
    // title bar out again (resize, leaving full screen, focus changes).
    let relayoutEvents: [NSNotification.Name] = [
      NSWindow.didResizeNotification,
      NSWindow.didEndLiveResizeNotification,
      NSWindow.didExitFullScreenNotification,
      NSWindow.didBecomeKeyNotification,
      NSWindow.didBecomeMainNotification,
    ]
    for name in relayoutEvents {
      NotificationCenter.default.addObserver(
        self, selector: #selector(layoutTrafficLights), name: name, object: self)
    }
    // The Dart side switches to the hidden title bar shortly after launch.
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in
      self?.layoutTrafficLights()
    }
  }

  /// Centers close / minimize / zoom vertically in the app's top bar.
  @objc private func layoutTrafficLights() {
    // In full screen macOS shows its own slide-down title bar: leave it alone.
    guard !styleMask.contains(.fullScreen),
      let close = standardWindowButton(.closeButton),
      let titlebarView = close.superview,
      let titlebarContainer = titlebarView.superview
    else { return }

    // Grow the (transparent) title bar to the top bar's height so the buttons
    // aren't clipped once they move down.
    var containerFrame = titlebarContainer.frame
    containerFrame.size.height = topBarHeight
    containerFrame.origin.y = frame.height - topBarHeight
    titlebarContainer.frame = containerFrame

    var titlebarFrame = titlebarView.frame
    titlebarFrame.size.height = topBarHeight
    titlebarFrame.origin.y = 0
    titlebarView.frame = titlebarFrame

    let buttons: [NSWindow.ButtonType] = [.closeButton, .miniaturizeButton, .zoomButton]
    for (index, type) in buttons.enumerated() {
      guard let button = standardWindowButton(type) else { continue }
      let y = ((topBarHeight - button.frame.height) / 2).rounded()
      button.setFrameOrigin(
        NSPoint(x: trafficLightLeft + CGFloat(index) * trafficLightSpacing, y: y))
    }
  }
}
