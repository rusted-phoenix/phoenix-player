#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/encodable_value.h>
#include <flutter/flutter_view_controller.h>
#include <flutter/method_channel.h>

#include <memory>
#include <set>
#include <string>

#include "win32_window.h"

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

  // Lets the app close itself, so that a film's position is saved first. False
  // when it was asked before, or can't be.
  bool AskToClose(HWND hwnd);

  // Passes on what another start of the app was asked to open. False when this
  // window is about to close: that start then waits for its end and goes on
  // itself.
  bool TakeStart(const COPYDATASTRUCT& data);

  // Whether UpdateFullScreenFrame last hid the border and corners.
  bool frame_hidden_ = false;

  // Whether AskToClose has asked.
  bool closing_ = false;

  // Whether the app closes, on its own or because AskToClose has asked.
  bool leaving_ = false;

  // The starts whose request TakeStart passed on. One that got no answer in
  // time asks again, and both messages arrive.
  std::set<std::wstring> starts_;

  // The project to run.
  flutter::DartProject project_;

  // The Flutter instance hosted by this window.
  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;

  // To `DesktopDropHost`, which opens what a second start was given and closes
  // the app, and from `closeDesktopApp`, which says that it does.
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>>
      open_channel_;
};

#endif  // RUNNER_FLUTTER_WINDOW_H_
