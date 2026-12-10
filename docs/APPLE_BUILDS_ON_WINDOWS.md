# Checking the macOS and iOS builds from Windows

The macOS app and the iOS IPA are only built by the Release workflow, on GitHub's macOS
runners. If a change breaks one of them, you find out after pushing, from a red run. This
guide sets up a macOS virtual machine on a Windows PC so you can compile both apps
**before** you push, with one command.

**What you get:** the same build steps the workflow runs (`flutter build macos --release`
for Apple Silicon, the iOS FFmpeg build and `flutter build ios --release --no-codesign`),
on your current working tree, uncommitted changes included. Breakage in Rust, Dart,
plugins, CocoaPods, Xcode project settings or the FFmpeg scripts shows up in minutes.

**What you don't get:**

- **No running or testing the app.** Flutter on macOS draws with Metal. The VM's virtual
  GPU provides Metal only on some host GPUs (see [GPUs](#gpus)), and even then it is not a
  real Mac. Test UI and playback on a real Mac or iPhone.
- **Not quite the workflow's Xcode.** macOS in the VM runs on an emulated Intel CPU, and
  Xcode 26 is the last Xcode for Intel Macs; the workflow uses a newer one. Problems that
  only a newer Xcode has still show up only in CI. They are rare.
- **No signing.** Neither does the workflow: the macOS app is ad-hoc signed and the IPA
  unsigned.

> **Licence:** Apple's macOS licence only allows running macOS on Apple hardware. Running it
> in a VM on a PC is your decision, made under your own responsibility. This guide is
> optional: CI builds every platform anyway.

## What you need

| | |
|---|---|
| Windows | 10 21H2+ or 11, x64, with this repository's Windows setup done (`tools\setup-windows.ps1`) and Git for Windows (the scripts use its Git Bash) |
| CPU | Virtualization enabled in the firmware, and the **Windows Hypervisor Platform** feature on |
| RAM | 16 GB or more (macOS gets about 5–8 GB) |
| Disk | About 100 GB free on an SSD (macOS ~20 GB, Xcode + iOS platform ~31 GB, toolchains and build caches ~15 GB) |
| GPU | Any that supports Vulkan. Only needed for WSM's own display |
| Apple ID | A free one, to download Xcode |
| Time | 2–3 hours once, mostly downloads and macOS installation |

## 1. Install WSM

[WSM ("Windows Subsystem for macOS")](https://github.com/mxhm11cr/WSM) installs and runs
macOS in a QEMU virtual machine and shows its app windows on the Windows desktop. Download
the installer from its releases page and let its setup install macOS. That takes 40–60
minutes or more, and on some PCs a retry. WSM is young software; check its README and
issues if setup stalls.

When setup is done, WSM has created a macOS user named `wsm` and lets Windows reach it over
SSH on `127.0.0.1:2222` with its own key. The scripts below use exactly that; you don't
need to configure anything.

**Keep a macOS app open while you build.** The VM can freeze when no macOS window is in
use; any open app (App Store, say) prevents it. In WSM Settings, more memory for macOS
(8 GB instead of the default) makes builds faster.

## 2. Install Xcode

The App Store in the VM won't offer Xcode: its current Xcode needs a newer macOS than Intel
Macs can run. Get it from Apple's developer site instead:

1. Open <https://developer.apple.com/download/all/>, sign in with your Apple ID and search
   for **Xcode 26**. Pick the newest 26.x and download its **Universal** `.xip`
   (`Xcode_26.x_Universal.xip`). The "Apple silicon" download won't run in the VM.
2. Copy and unpack it into the VM (several minutes):

   ```powershell
   powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1 -Target setup -Xcode "$env:USERPROFILE\Downloads\Xcode_26.6_Universal.xip"
   ```

3. In the VM, open **Terminal** and run these three commands. `sudo` asks for the `wsm`
   user's password, which WSM keeps in
   `%LOCALAPPDATA%\Programs\WSM\runtime\config\guest\password` on Windows:

   ```sh
   sudo xcode-select -s /Applications/Xcode.app
   sudo xcodebuild -license accept
   sudo xcodebuild -runFirstLaunch
   ```

If macOS offers to install the "command line developer tools", you can let it or cancel
it; Xcode includes them.

## 3. Prepare the build tools

```powershell
powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1 -Target setup
```

This runs [`tools/mac-vm-setup.sh`](../tools/mac-vm-setup.sh) in the VM, as the `wsm`
user, without sudo or Homebrew:

- **Rust** (rustup, with the macOS and iOS targets).
- **Flutter**, the same version as on your Windows PC.
- **Ruby 3.4 and CocoaPods.** macOS's own Ruby is 2.6, too old for current CocoaPods, so
  this uses Homebrew's relocatable "portable Ruby".
- **autoconf, automake, libtool and pkg-config**, which the iOS FFmpeg build needs.
  libtool goes in as `glibtool` so Xcode keeps using Apple's own `libtool`.
- **Xcode's iOS platform**, about 10 GB. Without it Xcode has no iOS build target.

Each part is skipped if it's already there. Run it again after you upgrade Flutter on
Windows, so both stay on the same version.

## 4. Check the builds

```powershell
powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1            # macOS and iOS
powershell -ExecutionPolicy Bypass -File tools\mac-vm-check.ps1 -Target ios
```

The script copies your working tree into the VM (`~/dev/phoenix-player`), builds, and
prints `OK` or the error lines. Full logs stay in the VM as `~/dev/check-macos.log` and
`~/dev/check-ios.log`. The first build of each takes 10–15 minutes; later ones take a few
minutes, because the Rust and Xcode caches stay in the VM.

To check everything the workflows check (Rust and Flutter tests, changelog, Windows,
Android, macOS and iOS) in one go, use the pre-push check. Without WSM it skips the Apple
step with a note:

```powershell
powershell -ExecutionPolicy Bypass -File tools\pre-push-check.ps1
```

## GPUs

WSM's virtual GPU (`reims-vgpu`) gives macOS Metal by translating it to Vulkan on your
graphics card. **On AMD Radeon GPUs, integrated ones included, it currently fails**:
windows turn black within seconds to minutes and the VM's log (`reims-ctl logs`) shows
`rt-device-lost`. A fix is in progress in WSM (see its issues about AMD).

For compile checks you don't need Metal. Switch the VM to the plain VMware display, which
works on any GPU. Stop macOS first; `reims-ctl` comes with WSM:

```powershell
$wsm = "$env:LOCALAPPDATA\Programs\WSM"
$env:REIMS_CTL_CONFIG_DIR = "$wsm\runtime\config\reims-ctl"
$env:REIMS_CTL_DATA_DIR = "$wsm\runtime\reims-ctl"
& "$wsm\cache\cargo\bin\reims-ctl.exe" set wsm-default --graphics vmware-svga
```

Then start macOS from WSM again. `--graphics reims-vgpu` switches back once WSM ships the
fix. With the VMware display, Phoenix Player's window stays white in the VM, which is
expected: there's no Metal.

## Troubleshooting

| Symptom | Cause and fix |
|---|---|
| `Can't reach the macOS VM on 127.0.0.1:2222` | macOS isn't running. Start it from WSM, open any app, try again. |
| A build hangs; SSH times out with no banner | The idle VM froze. Click into a macOS window or open an app; the build continues. |
| VM won't start after a forced stop: `Failed to unlink socket ... qmp.sock` | Leftover socket files from the killed VM. Quit WSM completely (window and tray) and open it again; restarting Windows also works. |
| `Found no destinations for the scheme 'Runner'` / `No Xcode build settings` | Xcode's iOS platform is missing. Run the setup again (step 3). |
| `xcode-select: error: Unable to get active developer directory` | Xcode isn't selected. Run the three `sudo` commands from step 2. |
| Xcode won't start, or `xcodebuild` says `Bad CPU type in executable` | That's the Apple-silicon-only Xcode. Download the Universal `.xip` (the setup script refuses the other one by its file name). |
| CocoaPods errors about Ruby versions | `pod` is from macOS's Ruby 2.6. Run the setup again; the scripts put Ruby 3.4 first on the PATH. |
