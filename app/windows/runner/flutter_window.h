#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/encodable_value.h>
#include <flutter/flutter_view_controller.h>
#include <flutter/method_channel.h>

#include <memory>

#include "win32_window.h"

// WM_COPYDATA from a second start: the path of a torrent file to open.
constexpr ULONG_PTR kOpenTorrentMessage = 0x50484F54;

// A window that does nothing but host a Flutter view.
class FlutterWindow : public Win32Window {
 public:
  // Creates a new FlutterWindow hosting a Flutter view running |project|.
  explicit FlutterWindow(const flutter::DartProject& project);
  virtual ~FlutterWindow();

 protected:
  // Win32Window:
  bool OnCreate() override;
  void OnDestroy() override;
  LRESULT MessageHandler(HWND window, UINT const message, WPARAM const wparam,
                         LPARAM const lparam) noexcept override;

 private:
  // Hides the Windows 11 window border and rounded corners while the window
  // fills its monitor (full screen) and brings them back afterwards.
  void UpdateFullScreenFrame(HWND hwnd);

  // Whether UpdateFullScreenFrame last hid the border and corners.
  bool frame_hidden_ = false;

  // The project to run.
  flutter::DartProject project_;

  // The Flutter instance hosted by this window.
  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;

  // To `DesktopDropHost`, which opens what a second start was given.
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>>
      open_channel_;
};

#endif  // RUNNER_FLUTTER_WINDOW_H_
