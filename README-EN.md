# SOCD Desk 1.0.0-rc.1 for Windows x64
Extract the portable ZIP and open socd-desk.exe. Select Everywhere in the first-run wizard. Last pressed on A/D and W/S gives conventional Snap Tap. Hold A, press D and release D: A becomes active again. Neutral cancels both held directions. The Home power button or Ctrl+Alt+F10 toggles processing. Existing installations retain their saved shortcut and settings. The tray menu includes Exit.

Home visualizes a projection of observed keys. Check validates the events delivered to its Windows window. Applications using other input paths may see different results. Keyboard hooks and SendInput may trigger antivirus or anti-cheat software. Some games prohibit this feature. Use it at your own risk and check server rules. A protected or elevated window may need explicit elevation through UAC. The application does not check for updates. Open Releases from About to check manually.

To uninstall, turn off startup, choose Exit and remove the extracted files. Alternatively run `socd-desk.exe --remove-startup` before deleting it. If the executable is already gone, run `reg.exe delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "SOCD Desk" /f` in PowerShell. Delete `%APPDATA%\SOCD Desk` to remove settings.

This package is unsigned. Compare Get-FileHash .\socd-desk.exe -Algorithm SHA256 with SHA256SUMS.txt. Submit possible false positives with the detection name and hash to https://www.microsoft.com/en-us/wdsi/filesubmission.

To build without installing Rust, select Actions → SOCD Desk Windows → Run workflow, choose the source branch, then download SOCD-Desk-portable. SOCD-Desk-evidence contains the renderer output and test results.
