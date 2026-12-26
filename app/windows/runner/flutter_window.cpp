#include "flutter_window.h"

#include <dwmapi.h>

#include <flutter/standard_method_codec.h>

#include <optional>
#include <string>

#include "flutter/generated_plugin_registrant.h"
#include "utils.h"

namespace {

// DWM attribute ids and values from the Windows 11 SDK, spelled out so the
// runner also builds with older SDKs. Windows 10 ignores both attributes.
constexpr DWORD kDwmWindowCornerPreference = 33;  // DWMWA_WINDOW_CORNER_PREFERENCE
constexpr DWORD kDwmBorderColor = 34;             // DWMWA_BORDER_COLOR
constexpr int kDwmCornerDoNotRound = 1;           // DWMWCP_DONOTROUND
constexpr int kDwmCornerRound = 2;                // DWMWCP_ROUND
constexpr COLORREF kDwmColorNone = 0xFFFFFFFE;    // DWMWA_COLOR_NONE
constexpr COLORREF kDwmColorDefault = 0xFFFFFFFF; // DWMWA_COLOR_DEFAULT

// Closes the window of an app that doesn't close itself in time.
constexpr UINT_PTR kCloseTimer = 0x5043;
constexpr UINT kCloseTimeoutMs = 2000;

// Whether |hwnd| is in full screen: its window rect is exactly its monitor's
// rect. Not IsZoomed: a window made full screen while maximized keeps
// WS_MAXIMIZE, and a plain maximized window overhangs its monitor by the
// resize border, so it never matches here.
bool CoversItsMonitor(HWND hwnd) {
  if (IsIconic(hwnd)) {
    return false;
  }
  RECT window;
  MONITORINFO info{};
  info.cbSize = sizeof(info);
  if (!GetWindowRect(hwnd, &window) ||
      !GetMonitorInfo(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                      &info)) {
    return false;
  }
  return EqualRect(&window, &info.rcMonitor) != FALSE;
}

}  // namespace

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

// Leaving through Flutter ends the message loop with the window still open. It
// has to go before the members do: their destructors destroy the engine without
// clearing flutter_controller_, and the window's last messages would reach it.
FlutterWindow::~FlutterWindow() {
  Destroy();
}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  open_channel_ =
      std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
          flutter_controller_->engine()->messenger(), "phoenix/open",
          &flutter::StandardMethodCodec::GetInstance());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    this->Show();
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  open_channel_ = nullptr;
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

void FlutterWindow::UpdateFullScreenFrame(HWND hwnd) {
  const bool full_screen = CoversItsMonitor(hwnd);
  if (full_screen == frame_hidden_) {
    return;
  }
  frame_hidden_ = full_screen;
  // The app asks for rounded corners (`configureDesktopWindow`), and Windows 11
  // then draws its 1 px window border and rounds the corners even when the
  // window fills the screen: a thin grey line along the screen edges in full
  // screen. Drop both while the window covers its monitor and restore them
  // when it leaves full screen.
  const int corner = full_screen ? kDwmCornerDoNotRound : kDwmCornerRound;
  const COLORREF border = full_screen ? kDwmColorNone : kDwmColorDefault;
  DwmSetWindowAttribute(hwnd, kDwmWindowCornerPreference, &corner,
                        sizeof(corner));
  DwmSetWindowAttribute(hwnd, kDwmBorderColor, &border, sizeof(border));
}

// Flutter asks the app too, but only while this is the last window of the
// process. Windows puts invisible ones of its own next to it.
bool FlutterWindow::AskToClose(HWND hwnd) {
  if (closing_ || !open_channel_ ||
      !SetTimer(hwnd, kCloseTimer, kCloseTimeoutMs, nullptr)) {
    return false;
  }
  closing_ = true;
  open_channel_->InvokeMethod("close", nullptr);
  return true;
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  // Watched before Flutter sees the message, because a plugin that handles it
  // ends the dispatch below.
  if (message == WM_WINDOWPOSCHANGED || message == WM_SIZE) {
    UpdateFullScreenFrame(hwnd);
  }
  if (message == WM_CLOSE && AskToClose(hwnd)) {
    return 0;
  }
  if (message == WM_TIMER && wparam == kCloseTimer) {
    DestroyWindow(hwnd);
    return 0;
  }

  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
    case WM_COPYDATA: {
      const auto* data = reinterpret_cast<const COPYDATASTRUCT*>(lparam);
      if (data->dwData != kOpenTorrentMessage || data->lpData == nullptr ||
          !open_channel_ || closing_) {
        break;
      }
      const std::wstring path(static_cast<const wchar_t*>(data->lpData),
                              data->cbData / sizeof(wchar_t));
      open_channel_->InvokeMethod(
          "openTorrent", std::make_unique<flutter::EncodableValue>(
                             Utf8FromUtf16(path.c_str())));
      return TRUE;
    }
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
