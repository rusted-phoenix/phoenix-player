#include "one_copy.h"

#include <shlobj.h>

#include <algorithm>
#include <cstdint>
#include <iterator>

#include "resource.h"
#include "utils.h"

namespace {

// How long a start waits for the other copy before it asks the user. A copy has
// its window within a second and is gone within seconds of closing it
// (FlutterWindow::EndSoon).
constexpr DWORD kPatienceMs = 10000;

// How long one message waits for its answer. The next one follows.
constexpr DWORD kAnswerMs = 2000;

std::wstring FullPath(const std::wstring& path) {
  const DWORD size = ::GetFullPathNameW(path.c_str(), 0, nullptr, nullptr);
  std::wstring full(size, L'\0');
  full.resize(::GetFullPathNameW(path.c_str(), size, full.data(), nullptr));
  return full.empty() ? path : full;
}

// The folder the library is in (`main.dart` picks it).
std::wstring LibraryFolder() {
  constexpr wchar_t kVariable[] = L"PHOENIX_DATA_DIR";
  std::wstring folder(::GetEnvironmentVariableW(kVariable, nullptr, 0), L'\0');
  folder.resize(::GetEnvironmentVariableW(
      kVariable, folder.data(), static_cast<DWORD>(folder.size())));
  if (!folder.empty()) {
    return folder;
  }
  PWSTR local = nullptr;
  if (SUCCEEDED(::SHGetKnownFolderPath(FOLDERID_LocalAppData, 0, nullptr,
                                       &local))) {
    folder = std::wstring(local) + L"\\Phoenix Player\\Phoenix Player";
  }
  ::CoTaskMemFree(local);
  return folder;
}

// The same name for a folder however it is written, and even by way of a link.
std::wstring LibraryName() {
  std::wstring folder = FullPath(LibraryFolder());
  // Only a folder that is there tells whether the way to it has a link in it.
  ::SHCreateDirectoryExW(nullptr, folder.c_str(), nullptr);
  HANDLE handle = ::CreateFileW(
      folder.c_str(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
      nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr);
  if (handle != INVALID_HANDLE_VALUE) {
    const DWORD size = ::GetFinalPathNameByHandleW(handle, nullptr, 0, 0);
    std::wstring real(size, L'\0');
    real.resize(::GetFinalPathNameByHandleW(handle, real.data(), size, 0));
    ::CloseHandle(handle);
    constexpr wchar_t kPrefix[] = L"\\\\?\\";
    if (real.rfind(kPrefix, 0) == 0 && real.find(L':') != std::wstring::npos) {
      real.erase(0, std::size(kPrefix) - 1);
    }
    if (!real.empty()) {
      folder = real;
    }
  }
  while (folder.size() > 3 && folder.back() == L'\\') {
    folder.pop_back();
  }
  ::CharLowerBuffW(folder.data(), static_cast<DWORD>(folder.size()));
  // FNV-1a: a name may not have a path in it, nor be as long as one.
  uint64_t hash = 14695981039346656037ull;
  const auto* bytes = reinterpret_cast<const unsigned char*>(folder.data());
  for (size_t i = 0; i < folder.size() * sizeof(wchar_t); ++i) {
    hash = (hash ^ bytes[i]) * 1099511628211ull;
  }
  return L"PhoenixPlayer." + std::to_wstring(hash);
}

// What this start was asked for. The other copy has another working folder.
StartRequest ThisStart() {
  StartRequest request;
  request.id = std::to_wstring(::GetCurrentProcessId()) + L"." +
               std::to_wstring(::GetTickCount64());
  int count = 0;
  wchar_t** arguments = ::CommandLineToArgvW(::GetCommandLineW(), &count);
  for (int i = 1; arguments != nullptr && i < count; ++i) {
    const std::wstring argument = arguments[i];
    if (Utf8FromUtf16(arguments[i]).rfind(kWaitForPidFlag, 0) == 0) {
      continue;
    }
    constexpr wchar_t kExtension[] = L".torrent";
    constexpr size_t kLength = std::size(kExtension) - 1;
    const bool is_file =
        argument.size() > kLength && argument.front() != L'-' &&
        _wcsicmp(argument.c_str() + argument.size() - kLength, kExtension) == 0;
    request.arguments.push_back(is_file ? FullPath(argument) : argument);
  }
  ::LocalFree(arguments);
  return request;
}

struct Search {
  const wchar_t* library;
  DWORD leaving;
  HWND window;
};

BOOL CALLBACK FindCopy(HWND window, LPARAM param) {
  auto* search = reinterpret_cast<Search*>(param);
  DWORD process = 0;
  ::GetWindowThreadProcessId(window, &process);
  if (process == search->leaving || !::GetPropW(window, search->library)) {
    return TRUE;
  }
  search->window = window;
  return FALSE;
}

std::wstring Text(UINT id) {
  const wchar_t* text = nullptr;
  const int length = ::LoadStringW(::GetModuleHandleW(nullptr), id,
                                   reinterpret_cast<wchar_t*>(&text), 0);
  return std::wstring(text != nullptr ? text : L"", length);
}

}  // namespace

StartRequest ReadStartRequest(const COPYDATASTRUCT& data) {
  StartRequest request;
  const auto* text = static_cast<const wchar_t*>(data.lpData);
  const wchar_t* end = text + data.cbData / sizeof(wchar_t);
  bool first = true;
  while (text != nullptr && text < end) {
    const wchar_t* stop = std::find(text, end, L'\0');
    if (first) {
      request.id.assign(text, stop);
      first = false;
    } else {
      request.arguments.emplace_back(text, stop);
    }
    text = stop + 1;
  }
  return request;
}

OneCopy::OneCopy() : library_(LibraryName()) {}

bool OneCopy::Claim(DWORD leaving) {
  if (Take(0)) {
    return true;
  }
  const StartRequest request = ThisStart();
  for (;;) {
    const ULONGLONG start = ::GetTickCount64();
    while (::GetTickCount64() - start < kPatienceMs) {
      const HWND window = FindWindowOfCopy(leaving);
      if (window != nullptr &&
          HandOver(window, request) == Answer::kTaken) {
        return false;
      }
      // Starting, closing or busy: it either ends or answers in a moment.
      if (Take(100)) {
        return true;
      }
    }
    if (::MessageBoxW(nullptr, Text(IDS_NOT_ANSWERING).c_str(),
                      L"Phoenix Player",
                      MB_RETRYCANCEL | MB_ICONWARNING | MB_SETFOREGROUND) !=
        IDRETRY) {
      return false;
    }
  }
}

void OneCopy::Show(HWND window) const {
  ::SetPropW(window, library_.c_str(), ::GetModuleHandleW(nullptr));
  // Also from starts with fewer rights than this copy has.
  ::ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, nullptr);
}

bool OneCopy::Take(DWORD milliseconds) {
  if (mutex_ == nullptr) {
    // Global: a library is one also for two sessions of the same user.
    const std::wstring name = L"Global\\" + library_;
    mutex_ = ::CreateMutexW(nullptr, FALSE, name.c_str());
    if (mutex_ == nullptr) {
      // Made by a copy with other rights, for example as administrator.
      mutex_ = ::OpenMutexW(SYNCHRONIZE, FALSE, name.c_str());
    }
    if (mutex_ == nullptr) {
      ::Sleep(milliseconds);
      return false;
    }
  }
  const DWORD result = ::WaitForSingleObject(mutex_, milliseconds);
  // Abandoned: the copy that had it crashed or was ended. The library is written
  // to a new file that then takes the place of the old one, so it is whole.
  return result == WAIT_OBJECT_0 || result == WAIT_ABANDONED;
}

HWND OneCopy::FindWindowOfCopy(DWORD leaving) const {
  Search search{library_.c_str(), leaving, nullptr};
  ::EnumWindows(FindCopy, reinterpret_cast<LPARAM>(&search));
  return search.window;
}

OneCopy::Answer OneCopy::HandOver(HWND window,
                                  const StartRequest& request) const {
  std::wstring text = request.id;
  text.push_back(L'\0');
  for (const std::wstring& argument : request.arguments) {
    text += argument;
    text.push_back(L'\0');
  }
  COPYDATASTRUCT data = {};
  data.dwData = kStartMessage;
  data.cbData = static_cast<DWORD>(text.size() * sizeof(wchar_t));
  data.lpData = text.data();
  DWORD_PTR taken = FALSE;
  if (::SendMessageTimeoutW(window, WM_COPYDATA, 0,
                            reinterpret_cast<LPARAM>(&data), SMTO_ABORTIFHUNG,
                            kAnswerMs, &taken) == 0) {
    return Answer::kNone;
  }
  if (taken != TRUE) {
    return Answer::kClosing;
  }
  // From here, because Windows lets only the program the user has just started
  // bring a window to the front. One that isn't visible yet shows itself with
  // its first frame.
  if (::IsWindowVisible(window)) {
    ::SetForegroundWindow(window);
  }
  return Answer::kTaken;
}
