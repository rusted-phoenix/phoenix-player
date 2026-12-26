#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <cstdio>
#include <cstdlib>
#include <functional>
#include <iterator>
#include <string>
#include <vector>

#include "flutter_window.h"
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
// still holds ports and files) and never passes the flag on to Dart.
constexpr char kWaitForPidFlag[] = "--wait-for-pid=";

std::vector<std::string> TakeWaitForPid(std::vector<std::string> args) {
  std::vector<std::string> rest;
  for (const std::string& arg : args) {
    if (arg.rfind(kWaitForPidFlag, 0) != 0) {
      rest.push_back(arg);
      continue;
    }
    const DWORD pid = std::strtoul(arg.c_str() + sizeof(kWaitForPidFlag) - 1,
                                   nullptr, 10);
    HANDLE old = pid != 0 ? ::OpenProcess(SYNCHRONIZE, FALSE, pid) : nullptr;
    if (old != nullptr) {
      ::WaitForSingleObject(old, 15000);
      ::CloseHandle(old);
    }
  }
  return rest;
}

// Names this user's library, for a mutex and a window property: each copy of
// the app keeps the library in memory and writes all of it, so a second one
// would undo what the first one saved.
std::wstring LibraryName() {
  wchar_t folder[1024] = {};
  ::GetEnvironmentVariableW(L"PHOENIX_DATA_DIR", folder, 1024);
  return L"PhoenixPlayer." +
         std::to_wstring(std::hash<std::wstring>{}(folder));
}

struct CopySearch {
  const wchar_t* library;
  HWND window;
};

BOOL CALLBACK FindCopy(HWND window, LPARAM param) {
  auto* search = reinterpret_cast<CopySearch*>(param);
  if (!::GetPropW(window, search->library)) {
    return TRUE;
  }
  search->window = window;
  return FALSE;
}

// The torrent file a start is asked to open, with its whole path: the open copy
// has another working folder. Empty when it is asked for anything else.
std::wstring TorrentToOpen(const std::vector<std::string>& arguments) {
  if (arguments.size() != 1) {
    return std::wstring();
  }
  int count = 0;
  wchar_t** args = ::CommandLineToArgvW(::GetCommandLineW(), &count);
  const std::wstring file = args != nullptr && count > 1 ? args[1] : L"";
  ::LocalFree(args);
  constexpr wchar_t kExtension[] = L".torrent";
  constexpr size_t kLength = std::size(kExtension) - 1;
  if (file.size() <= kLength || file.front() == L'-' ||
      _wcsicmp(file.c_str() + file.size() - kLength, kExtension) != 0) {
    return std::wstring();
  }
  std::wstring path(::GetFullPathNameW(file.c_str(), 0, nullptr, nullptr), L'\0');
  path.resize(::GetFullPathNameW(file.c_str(), static_cast<DWORD>(path.size()),
                                 path.data(), nullptr));
  return path;
}

// Hands |torrent| to an open copy. False when it doesn't take it.
bool SendTorrent(HWND window, const std::wstring& torrent) {
  COPYDATASTRUCT data = {};
  data.dwData = kOpenTorrentMessage;
  data.cbData = static_cast<DWORD>(torrent.size() * sizeof(wchar_t));
  data.lpData = const_cast<wchar_t*>(torrent.data());
  DWORD_PTR taken = FALSE;
  return ::SendMessageTimeoutW(window, WM_COPYDATA, 0,
                               reinterpret_cast<LPARAM>(&data),
                               SMTO_ABORTIFHUNG, 5000, &taken) != 0 &&
         taken == TRUE;
}

// Brings the window of an open copy to the front, with |torrent| if there is
// one; the first copy holds |mutex|. Waits for one that has no window yet; false
// when the last one closed instead.
bool ShowOpenCopy(HANDLE mutex, const std::wstring& library,
                  const std::wstring& torrent) {
  for (int i = 0; i < 100; ++i) {
    CopySearch search{library.c_str(), nullptr};
    ::EnumWindows(FindCopy, reinterpret_cast<LPARAM>(&search));
    if (search.window != nullptr) {
      if (::IsIconic(search.window)) {
        ::ShowWindow(search.window, SW_RESTORE);
      }
      // Not yet visible: it shows itself with its first frame.
      if (::IsWindowVisible(search.window)) {
        ::SetForegroundWindow(search.window);
      }
      if (!torrent.empty() && !SendTorrent(search.window, torrent)) {
        // Most likely closing: its end comes first.
        ::WaitForSingleObject(mutex, 2000);
        return false;
      }
      // It may have been about to close. A free mutex alone doesn't say so: the
      // copy found may have been opened with a file next to the first one.
      if (::WaitForSingleObject(mutex, 2000) == WAIT_TIMEOUT ||
          ::IsWindow(search.window)) {
        return true;
      }
    } else if (::WaitForSingleObject(mutex, 100) != WAIT_TIMEOUT) {
      return false;
    }
  }
  return false;
}

}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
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

  std::vector<std::string> command_line_arguments =
      TakeWaitForPid(GetCommandLineArguments());
  const std::wstring library = LibraryName();
  // Held until this process ends.
  HANDLE mutex = ::CreateMutexW(nullptr, TRUE, library.c_str());
  const bool is_open =
      mutex != nullptr && ::GetLastError() == ERROR_ALREADY_EXISTS;
  const std::wstring torrent = TorrentToOpen(command_line_arguments);
  // Anything else a start is asked for has no way to the open copy.
  if (is_open && (command_line_arguments.empty() || !torrent.empty()) &&
      ShowOpenCopy(mutex, library, torrent)) {
    return EXIT_SUCCESS;
  }

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1360, 840);
  if (!window.Create(L"Phoenix Player", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);
  ::SetPropW(window.GetHandle(), library.c_str(), instance);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  return EXIT_SUCCESS;
}
