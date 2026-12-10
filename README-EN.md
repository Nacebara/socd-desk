# SOCD Desk 1.0.0-rc.2 for Windows x64

Extract the ZIP and open `socd-desk.exe`. Choose an application or explicitly select Everywhere in the first-run wizard. If the selected-app list is empty, processing is available only in the Check window. Upgrades keep previous settings.

For A/D and W/S, Last pressed prioritizes the last key and restores the held key on release. Neutral cancels both directions during overlap. The power button or `Ctrl+Alt+F10` toggles processing. The Check screen shows events delivered by Windows to the test window.

Minimize and Close hide the window when the tray icon is available. The tray menu provides Open, Turn on or Turn off, Settings and Exit. To uninstall, turn off startup, choose Exit and remove the extracted files. `socd-desk.exe --remove-startup` also removes the startup entry. Settings are stored under `%APPDATA%\SOCD Desk`.

The keyboard hook and SendInput may trigger antivirus or game protection. Some games prohibit SOCD. Check the rules of your server. You assume the risk of use. An explicit elevation action opens the UAC prompt if needed.

This package is unsigned. Compare `Get-FileHash .\socd-desk.exe -Algorithm SHA256` with `SHA256SUMS.txt`. Submit suspected Defender false positives with the executable, detection name, version and SHA-256. [Microsoft submission portal](https://www.microsoft.com/en-us/wdsi/filesubmission)
