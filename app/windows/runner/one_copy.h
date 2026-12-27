#ifndef RUNNER_ONE_COPY_H_
#define RUNNER_ONE_COPY_H_

#include <windows.h>

#include <string>
#include <vector>

// WM_COPYDATA from another start of the app: what that start was asked to open.
// The window answers TRUE when it stays open and takes it, FALSE while it closes.
constexpr ULONG_PTR kStartMessage = 0x5048534D;

// One start of the app and what it was asked for, as it goes from one copy to
// another.
struct StartRequest {
  // Tells this start from all others: the copy that is slow to answer may get
  // the message more than once.
  std::wstring id;
  // The command line without the program. Paths of torrent files are whole.
  std::vector<std::wstring> arguments;
};

// Followed by the id of the process that this start replaces.
constexpr char kWaitForPidFlag[] = "--wait-for-pid=";

// Reads the message of |data|.
StartRequest ReadStartRequest(const COPYDATASTRUCT& data);

// Lets only one copy of the app work on a library. Each copy keeps the library
// in memory and writes all of it, so a second one would undo what the first one
// saved.
class OneCopy {
 public:
  OneCopy();

  // Makes this the copy that works on the library. If another one does, hands
  // it what this start was asked to open and returns false: this one has to end
  // without touching the library. Waits for a copy that closes or is still
  // starting, and asks the user when that takes too long. Time alone never makes
  // it true. |leaving| is the process this one replaces, or 0: it is not handed
  // anything.
  bool Claim(DWORD leaving);

  // Marks |window| as that of the copy that works on the library.
  void Show(HWND window) const;

 private:
  enum class Answer { kTaken, kClosing, kNone };

  // Whether the library is free and now belongs to this process, waiting for
  // |milliseconds| at most. It does until the process ends, however it ends.
  bool Take(DWORD milliseconds);

  // The window of the copy that has the library, or null.
  HWND FindWindowOfCopy(DWORD leaving) const;

  // Asks the copy with |window| to come to the front and open |request|.
  Answer HandOver(HWND window, const StartRequest& request) const;

  // Names the library, for the mutex and a property of the window.
  std::wstring library_;
  HANDLE mutex_ = nullptr;
};

#endif  // RUNNER_ONE_COPY_H_
