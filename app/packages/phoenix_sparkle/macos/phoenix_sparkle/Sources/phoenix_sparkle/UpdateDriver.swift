import Foundation
import Sparkle

/// Answers Sparkle in place of its standard windows and remembers where the update stands,
/// for the app's own update window to read.
///
/// The user has already pressed Update now when Sparkle starts, so "an update was found" is
/// answered with install. "Ready to install" waits for `install()`: the app decides when it
/// may quit. If the app quits before that, Sparkle installs the prepared update on its own.
@MainActor
final class UpdateDriver: NSObject, SPUUserDriver {
  /// The names of `SparklePhase` in `lib/phoenix_sparkle.dart`.
  private enum Phase: String {
    case idle, checking, downloading, preparing, ready, installing, failed
  }

  // Codes of Sparkle's `SUError` (SUErrors.h). The app turns them into its own texts.
  private static let noUpdateError = 1001
  private static let downloadError = 2001

  private var phase = Phase.idle
  private var received = 0
  private var total = 0
  private var errorCode = 0

  /// Sparkle's open question whether to install and restart.
  private var installReply: ((SPUUserUpdateChoice) -> Void)?

  /// What the channel's `status` sends.
  var status: [String: Any] {
    ["phase": phase.rawValue, "received": received, "total": total, "errorCode": errorCode]
  }

  /// Whether a prepared update waits for `install()`.
  var isReady: Bool { installReply != nil }

  /// Forgets an earlier attempt.
  func begin() {
    phase = .checking
    received = 0
    total = 0
    errorCode = 0
  }

  /// Installs the prepared update: Sparkle quits the app and starts the new version.
  func install() {
    guard let reply = installReply else { return }
    installReply = nil
    phase = .installing
    reply(.install)
  }

  private func fail(_ error: any Error) {
    let error = error as NSError
    if error.domain == SUSparkleErrorDomain {
      errorCode = error.code
    } else {
      errorCode = error.domain == NSURLErrorDomain ? Self.downloadError : 0
    }
    phase = .failed
  }

  private func askToInstall(_ reply: @escaping (SPUUserUpdateChoice) -> Void) {
    installReply = reply
    phase = .ready
  }

  // MARK: SPUUserDriver

  /// Not asked: `SUEnableAutomaticChecks` is set to NO in Info.plist.
  func show(
    _ request: SPUUpdatePermissionRequest,
    reply: @escaping (SUUpdatePermissionResponse) -> Void
  ) {
    reply(SUUpdatePermissionResponse(automaticUpdateChecks: false, sendSystemProfile: false))
  }

  func showUserInitiatedUpdateCheck(cancellation: @escaping () -> Void) {
    phase = .checking
  }

  func showUpdateFound(
    with appcastItem: SUAppcastItem, state: SPUUserUpdateState,
    reply: @escaping (SPUUserUpdateChoice) -> Void
  ) {
    if appcastItem.isInformationOnlyUpdate {
      errorCode = Self.noUpdateError
      phase = .failed
      reply(.dismiss)
    } else if state.stage == .installing {
      // Prepared earlier. Answering "install" here would restart the app at once.
      askToInstall(reply)
    } else {
      reply(.install)
    }
  }

  // The app shows the notes itself.
  func showUpdateReleaseNotes(with downloadData: SPUDownloadData) {}
  func showUpdateReleaseNotesFailedToDownloadWithError(_ error: any Error) {}

  func showUpdateNotFoundWithError(_ error: any Error, acknowledgement: @escaping () -> Void) {
    fail(error)
    acknowledgement()
  }

  func showUpdaterError(_ error: any Error, acknowledgement: @escaping () -> Void) {
    fail(error)
    acknowledgement()
  }

  func showDownloadInitiated(cancellation: @escaping () -> Void) {
    received = 0
    total = 0
    phase = .downloading
  }

  func showDownloadDidReceiveExpectedContentLength(_ expectedContentLength: UInt64) {
    total = Int(clamping: expectedContentLength)
  }

  func showDownloadDidReceiveData(ofLength length: UInt64) {
    received += Int(clamping: length)
  }

  func showDownloadDidStartExtractingUpdate() {
    phase = .preparing
  }

  func showExtractionReceivedProgress(_ progress: Double) {}

  func showReady(toInstallAndRelaunch reply: @escaping (SPUUserUpdateChoice) -> Void) {
    askToInstall(reply)
  }

  func showInstallingUpdate(
    withApplicationTerminated applicationTerminated: Bool,
    retryTerminatingApplication: @escaping () -> Void
  ) {
    phase = .installing
  }

  func showUpdateInstalledAndRelaunched(
    _ relaunched: Bool, acknowledgement: @escaping () -> Void
  ) {
    acknowledgement()
  }

  /// The end, whatever it was. Without an error before it, the user refused macOS's password
  /// prompt: nothing to report.
  func dismissUpdateInstallation() {
    installReply = nil
    if phase != .failed { phase = .idle }
  }
}
