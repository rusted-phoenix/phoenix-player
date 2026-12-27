#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

#include "flutter_window.h"
#include "one_copy.h"
#include "utils.h"

namespace {

// The media plugins write directly to the C runtime, including renderer
// details and texture addresses. Keep those streams off the parent console.
// Rust diagnostics use the Win32 standard error handle, independently of
// the CRT. Preserve that handle only for an explicitly enabled code level.
void ConfigureDiagnosticOutput() {
  wchar_t level[8] = {};
  const DWORD count = ::GetEnvironmentVariableW(L"RUST_LOG", level, 8);
  HANDLE sink = nullptr;
  if (count > 0 && count < 8 &&
      (!_wcsicmp(level, L"error") || !_wcsicmp(level, L"warn") ||
       !_wcsicmp(level, L"info") || !_wcsicmp(level, L"debug") ||
       !_wcsicmp(level, L"trace"))) {
    HANDLE self = ::GetCurrentProcess();
    HANDLE original = ::GetStdHandle(STD_ERROR_HANDLE);
    if (original && original != INVALID_HANDLE_VALUE) {
      ::DuplicateHandle(self, original, self, &sink, 0, FALSE, DUPLICATE_SAME_ACCESS);
    }
  }
  FILE* unused = nullptr;
  freopen_s(&unused, "NUL", "w", stdout);
  freopen_s(&unused, "NUL", "w", stderr);
  if (sink) ::SetStdHandle(STD_ERROR_HANDLE, sink);
}

// Set by the Dart render watchdog when it restarts the app after the GPU
// context was lost: the new instance waits for the old one to be gone (it
// still holds ports and files) and never passes the flag on to Dart. Returns
// the process id, or 0 without the flag.
DWORD TakeWaitForPid(std::vector<std::string>& args) {
  DWORD pid = 0;
  std::vector<std::string> rest;
  for (std::string& arg : args) {
    if (arg.rfind(kWaitForPidFlag, 0) == 0) {
      pid = std::strtoul(arg.c_str() + sizeof(kWaitForPidFlag) - 1, nullptr, 10);
    } else {
      rest.push_back(std::move(arg));
    }
  }
  args = std::move(rest);
  HANDLE old = pid != 0 ? ::OpenProcess(SYNCHRONIZE, FALSE, pid) : nullptr;
  if (old != nullptr) {
    ::WaitForSingleObject(old, 15000);
    ::CloseHandle(old);
  }
  return pid;
}

}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  std::vector<std::string> command_line_arguments = GetCommandLineArguments();
  const DWORD leaving = TakeWaitForPid(command_line_arguments);
  OneCopy one_copy;
  if (!one_copy.Claim(leaving)) {
    return EXIT_SUCCESS;
  }

  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  ConfigureDiagnosticOutput();

  // Initialize COM, so that it is available for use in the library and/or
  // plugins.
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  flutter::DartProject project(L"data");

  // Skia, not Impeller: on Windows Impeller renders through its OpenGL ES
  // backend on ANGLE. Measured on an AMD RX 6700 XT it delivered about half the
  // frame rate of Skia while scrolling poster grids, with 0.5 s raster stalls.
  // (A rare crash/deadlock inside the AMD D3D11 driver under extreme scrolling
  // happens with either renderer and on either GPU; nothing here avoids it.)
  project.set_impeller_switch(flutter::ImpellerSwitch::Disabled);
  // Prefer the discrete GPU on dual-GPU machines. media_kit creates its video
  // surface on the default adapter (the one driving the display), so Flutter
  // must render there too or the video texture can't be shared (black video).
  project.set_gpu_preference(flutter::GpuPreference::HighPerformancePreference);

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1360, 840);
  if (!window.Create(L"Phoenix Player", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);
  one_copy.Show(window.GetHandle());

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  return EXIT_SUCCESS;
}
