import Cocoa
import FlutterMacOS
import Sparkle

/// Channel `app.phoenix.player/sparkle` (`lib/phoenix_sparkle.dart`): `start` looks for the
/// update, downloads and prepares it, `status` says where it stands, `install` restarts into
/// it. Sparkle shows no window: `UpdateDriver` answers it and the app's own update window
/// shows the state (ADR 0072).
///
/// Feed, key and the sandbox installer service come from the app's Info.plist (`SUFeedURL`,
/// `SUPublicEDKey`, `SUEnableInstallerLauncherService`); Sparkle's own scheduled checks are
/// off (`SUEnableAutomaticChecks` = NO): the app's check finds releases and the user starts
/// the update.
public class PhoenixSparklePlugin: NSObject, FlutterPlugin {
  @MainActor private lazy var driver = UpdateDriver()

  /// Made on first use, so Sparkle does nothing unless the user asks for an update. Kept
  /// afterwards, so a prepared update is still installed when the app quits.
  @MainActor private var updater: SPUUpdater?

  public static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(
      name: "app.phoenix.player/sparkle", binaryMessenger: registrar.messenger)
    registrar.addMethodCallDelegate(PhoenixSparklePlugin(), channel: channel)
  }

  public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    // Flutter calls plugins on the main thread.
    MainActor.assumeIsolated {
      switch call.method {
      case "start":
        do {
          try start()
          result(nil)
        } catch {
          result(FlutterError(code: "sparkle", message: "Sparkle did not start", details: nil))
        }
      case "status":
        result(driver.status)
      case "install":
        driver.install()
        result(nil)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  @MainActor private func start() throws {
    if driver.isReady { return }
    let updater = try self.updater ?? makeUpdater()
    self.updater = updater
    driver.begin()
    updater.checkForUpdates()
  }

  @MainActor private func makeUpdater() throws -> SPUUpdater {
    let updater = SPUUpdater(
      hostBundle: .main, applicationBundle: .main, userDriver: driver, delegate: nil)
    try updater.start()
    return updater
  }
}
