import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  /// Geometry of the app's floating top-bar islands (`PhoenixMetrics` in
  /// `lib/ui/theme/phoenix_theme.dart`): they start `shellBarTop` below the
  /// window top, are `islandHeight` tall and sit on the `pageGutter`. The
  /// first island is the traffic lights' own (`MacTrafficLightIsland` in
  /// `lib/ui/desktop/window_chrome.dart`, `kMacTrafficLightIslandWidth` wide):
  /// the buttons are centered in it, so they sit in glass like every control.
  private let shellBarTop: CGFloat = 14
  private let islandHeight: CGFloat = 52
  private let pageGutter: CGFloat = 40
  private let trafficLightIslandWidth: CGFloat = 96

  /// Distance between the buttons' left edges, read from AppKit's own layout
  /// before the buttons are first moved (it differs between macOS versions).
  private var trafficLightSpacing: CGFloat?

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
    for delay in [0.3, 1.0] {
      DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
        self?.layoutTrafficLights()
      }
    }
  }

  /// Moves close / minimize / zoom into the middle of their top-bar island.
  @objc private func layoutTrafficLights() {
    // In full screen macOS shows its own slide-down title bar: leave it alone.
    guard !styleMask.contains(.fullScreen),
      let close = standardWindowButton(.closeButton),
      let miniaturize = standardWindowButton(.miniaturizeButton),
      let titlebarView = close.superview,
      let titlebarContainer = titlebarView.superview
    else { return }

    if trafficLightSpacing == nil {
      let spacing = miniaturize.frame.minX - close.frame.minX
      trafficLightSpacing = spacing > close.frame.width ? spacing : close.frame.width + 6
    }
    let spacing = trafficLightSpacing ?? 20

    // Grow the (transparent) title bar so the buttons aren't clipped once they
    // move down: twice the distance to the islands' middle line keeps that
    // line in the bar's vertical center.
    let center = shellBarTop + islandHeight / 2
    let barHeight = center * 2
    var containerFrame = titlebarContainer.frame
    containerFrame.size.height = barHeight
    containerFrame.origin.y = frame.height - barHeight
    titlebarContainer.frame = containerFrame

    var titlebarFrame = titlebarView.frame
    titlebarFrame.size.height = barHeight
    titlebarFrame.origin.y = 0
    titlebarView.frame = titlebarFrame

    // Center the three buttons horizontally in their island.
    let clusterWidth = 2 * spacing + close.frame.width
    let left = (pageGutter + (trafficLightIslandWidth - clusterWidth) / 2).rounded()
    let buttons: [NSWindow.ButtonType] = [.closeButton, .miniaturizeButton, .zoomButton]
    for (index, type) in buttons.enumerated() {
      guard let button = standardWindowButton(type) else { continue }
      // Title bar coordinates grow upwards; the bar is 2 * center tall, so its
      // vertical middle is the islands' middle line.
      let y = ((barHeight - button.frame.height) / 2).rounded()
      button.setFrameOrigin(NSPoint(x: left + CGFloat(index) * spacing, y: y))
    }
  }
}
