import Cocoa
import FlutterMacOS
import Sparkle

/// Channel `app.phoenix.player/sparkle`: `checkForUpdates` opens Sparkle's own update
/// window. Feed, key and the sandbox installer service come from the app's Info.plist
/// (`SUFeedURL`, `SUPublicEDKey`, `SUEnableInstallerLauncherService`); Sparkle's own
/// scheduled checks are off (`SUEnableAutomaticChecks` = NO): the app's check finds
/// releases and the user starts the update.
public class PhoenixSparklePlugin: NSObject, FlutterPlugin {
  /// Made on first use, so Sparkle does nothing (and can't show a setup error) unless
  /// the user asks for an update. Kept afterwards so "Install on Quit" still works.
  private var controller: SPUStandardUpdaterController?

  public static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(
      name: "app.phoenix.player/sparkle", binaryMessenger: registrar.messenger)
    registrar.addMethodCallDelegate(PhoenixSparklePlugin(), channel: channel)
  }

  public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    switch call.method {
    case "checkForUpdates":
      let controller = self.controller ?? SPUStandardUpdaterController(
        startingUpdater: true, updaterDelegate: nil, userDriverDelegate: nil)
      self.controller = controller
      controller.checkForUpdates(nil)
      result(nil)
    default:
      result(FlutterMethodNotImplemented)
    }
  }
}
