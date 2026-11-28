import AuthenticationServices
import Flutter
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  private var authSession: ASWebAuthenticationSession?
  private lazy var authPresenter = WebAuthPresenter()

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)

    let authChannel = FlutterMethodChannel(
      name: "app.phoenix.player/auth",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    authChannel.setMethodCallHandler { [weak self] call, result in
      guard let self = self else { return }
      switch call.method {
      case "webAuth":
        guard
          let args = call.arguments as? [String: Any],
          let urlStr = args["url"] as? String,
          let scheme = args["scheme"] as? String,
          let url = URL(string: urlStr),
          url.scheme == "https"
        else {
          result(
            FlutterError(
              code: "INVALID_ARGS",
              message: "Missing https url or callback scheme",
              details: nil
            )
          )
          return
        }
        self.startWebAuth(url: url, callbackScheme: scheme, result: result)
      case "cancelWebAuth":
        self.authSession?.cancel()
        self.authSession = nil
        result(nil)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  private func startWebAuth(url: URL, callbackScheme: String, result: @escaping FlutterResult) {
    authSession?.cancel()
    authSession = nil

    var completed = false
    let finish: (Any?) -> Void = { [weak self] payload in
      DispatchQueue.main.async {
        guard !completed else { return }
        completed = true
        self?.authSession = nil
        result(payload)
      }
    }

    let session = ASWebAuthenticationSession(
      url: url,
      callbackURLScheme: callbackScheme
    ) { callbackURL, error in
      if let callbackURL = callbackURL {
        finish(callbackURL.absoluteString)
      } else if let nsErr = error as NSError?,
                nsErr.domain == ASWebAuthenticationSessionErrorDomain,
                nsErr.code == ASWebAuthenticationSessionError.canceledLogin.rawValue {
        finish(
          FlutterError(
            code: "CANCELLED",
            message: "Trakt sign-in was cancelled",
            details: nil
          )
        )
      } else {
        finish(
          FlutterError(
            code: "AUTH_FAILED",
            message: error?.localizedDescription ?? "Trakt sign-in failed",
            details: nil
          )
        )
      }
    }
    session.presentationContextProvider = authPresenter
    session.prefersEphemeralWebBrowserSession = false
    authSession = session
    if !session.start() {
      finish(
        FlutterError(
          code: "START_FAILED",
          message: "Could not start browser sign-in",
          details: nil
        )
      )
    }
  }
}

private final class WebAuthPresenter: NSObject, ASWebAuthenticationPresentationContextProviding {
  func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    if let window = scenes.flatMap(\.windows).first(where: \.isKeyWindow) {
      return window
    }
    if let window = scenes.flatMap(\.windows).first {
      return window
    }
    return ASPresentationAnchor()
  }
}
