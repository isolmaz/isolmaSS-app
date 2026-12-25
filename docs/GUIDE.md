# isolmaSS guide

The interface is in English and Turkish. It follows the Windows display language (Turkish for Turkish Windows, English otherwise); change it under **Settings → General → Language**. Labels below are the English ones.

Everything about using the app. Sharing and the Worker are covered in [CLOUDFLARE.md](CLOUDFLARE.md); security in [SECURITY.md](../SECURITY.md).

## Use

1. Start `isolmass.exe`; it stays in the notification area. Launching it again opens Settings of the running instance. If the taskbar is not ready yet, the capture shortcut already works and the icon appears as soon as Windows accepts it.
2. Press **PrintScreen**, click the tray icon, or choose **Take screenshot** from the tray menu. The shortcut and an optional delay are configurable; the notification that announces a delayed capture is gone before the screenshot is taken. **Capture last region** in the tray menu opens the editor with the region you last copied, saved, uploaded or pinned already selected. Copy, Save, Upload and Pin to screen set it; it is forgotten when the app quits, and the menu item is grayed out until one of them has run. The region is cut to the bounding rectangle of the screens that are connected now; if it no longer touches any monitor, or less than 8 × 8 pixels of it remain, the editor opens without a region.
3. Drag a region of at least 8 × 8 pixels, or click a visible window or an open menu when window snapping is on; a click on the desktop selects that monitor. **Ctrl+A** selects the whole monitor under the pointer instead (with a region already selected, it changes that region to the monitor, and Ctrl+Z undoes it). While you choose, a magnifier beside the pointer shows the pixels around it, with the one under the pointer marked, its position on the screen and its color as `#RRGGBB`. Resize from the corners or edge midpoints; drag the size label above the top-left corner to move the selection. Drawings move along with it, except **Blur** and **Redact** boxes: they stay on the pixels they cover.
   Screenshots have standard 8-bit color. On a monitor with Windows HDR on, they can look brighter or paler than the screen.
4. Draw with **Select/move**, **Frame**, **Arrow** and **Pen**, or open the chevron for **Ellipse**, **Line**, **Highlighter**, **Text**, **Numbered steps**, **Blur**, opaque **Redact** and **Pick color**. **All commands** (the button with the three dots, or F10/Apps) lists every command, also those without a button; before you have a region, F10 offers the few that work without one. While you draw, move or resize something, the toolbar, the size label and notices step aside; they come back when you release the mouse button or cancel. Select a drawing to move, recolor, resize, change its width or delete it. The dashed selection box sits outside the stroke, so it never cuts through a thick line. Undo and redo cover every edit, up to the last 50 steps.
5. Choose **Copy**, **Save**, Save as (Ctrl+Shift+S), **Upload** or **Pin to screen** (Ctrl+T). Editor chrome, handles and unfinished previews never appear in the output.

**Save** writes the file in the background, so the editor closes at once. If the file cannot be written, the app tells you why (for example a full disk, no access or a folder that cannot be reached) and keeps the screenshot: in the editor if that is still open, otherwise on the desktop as a pin, where a right-click saves it to another folder or copies it. Quitting waits for a running save. **Save as** offers PNG and JPEG: a name that ends in `.png`, `.jpg` or `.jpeg` decides the format, and any other name gets the extension of the selected type.

**Upload** closes the editor at once and shows a small card in the bottom-right corner: *Uploading… 42%* with real progress, then *Uploaded · link copied* with the link, **Copy**, **Open** and **Delete**. The link is already on the clipboard. **Delete** asks first, then removes the image from your Worker, so the link stops working at once, and says whether that worked. The card also says when the link is password-protected. The first **Upload** opens Cloudflare setup instead (see below).

- **For one upload with its own password or expiry,** choose **Upload with password or expiry…** under **All commands** (the button with the three dots, or F10/Apps). Leave the password empty for the usual behavior. The card says when the link expires, and **Try again** keeps both choices. An own expiry needs an up-to-date Worker; the dialog tells you when yours is too old. Details: [CLOUDFLARE.md](CLOUDFLARE.md#cloudflare-sharing).
- **An image can be at most 10 MB.** A larger PNG is sent as JPEG instead, with the quality set under **Settings → Saving**, and the card says so. If the JPEG is too large as well, the editor stays open and tells you.
- **When a limit of your Worker is near,** the card names it. It also mentions, once per version, that an update for your Worker is available; install it with **Update Worker** under **Settings → Sharing → Cloudflare**.
- **If an upload fails,** the clipboard is left unchanged and the card shows the reason (for example a full Worker or the daily limit, with what to change). It stays, with the only copy of your screenshot, until you choose **Try again** or **Save** (into the screenshots folder); closing it asks before the screenshot is discarded.
- **Closing the card while it uploads** cancels the upload and discards the screenshot. If the image had already reached your Worker, it is deleted there; if that is not possible, the card comes back and says so.
- **Several uploads** each get their own card, stacked above each other, and each reports its own link or failure. The link that arrived last is on the clipboard.
- **From the keyboard,** the tray menu offers **Copy last link** after an upload and **Retry failed upload** while a failed card is open. Screen readers announce each result.
- **If you quit** while a failed card is open, its screenshot is saved in the screenshots folder. The same happens when Windows shuts down or you sign out while a card is uploading or has failed; Windows then also waits up to 20 seconds for a running upload.

The card does not appear in screen captures on Windows 10 version 2004 and later.

Once the card shows *Uploaded*, **drag the image from the card** (anywhere except its buttons) into a chat, a browser upload field or a folder. The drop receives the image as a file and the share link as text, so a text field gets the link. The card stays while you drag. A fading card cannot be dragged. If the file copy cannot be made, the drag still carries the link.

**Pin to screen** (Ctrl+T, or the F10 menu) closes the editor and keeps the selection, with your drawings, on the desktop in a borderless always-on-top window with a thin amber border. Drag it to move it; scroll to zoom around the pointer from 25 % to 400 %; double-click or press Esc to close it; press Ctrl+C to copy the image. Right-click for **Copy**, **Save as…** and **Close**. A pin appears without taking the keyboard focus from the app you were using; click it once, or choose **Go to the pin** in the tray menu, and then Esc, Ctrl+C and the Menu key work. With several pins the command is **Go to the next pin** and goes from one to the other; the pin that has the keyboard shows a thicker border. **Close all pins** in the tray menu closes them together. If the display a pin is on is disconnected or changes its resolution, the pin comes back onto a connected screen. Pins do not appear in the taskbar and are not saved: they close when you close them or quit the app.

**Copy text** (Ctrl+Shift+C, or the F10 menu) reads the text in the selection and puts it on the clipboard, one line per line, and reports *Text copied* in a notice inside the editor; the editor stays open unless **Close after an action** is on, in which case it closes and the same message appears as a tray notification. **Redact emails and phone numbers** (Ctrl+Shift+R) adds an opaque Redact box over each email address and phone number it finds, as a single undo step, and keeps the editor open; the notice says *Redacted N items*. If nothing is found, the notice says *No text found in the selection* or *No email addresses or phone numbers found*. Both run in the background, with a notice for as long as they work, and only one at a time. Until the redaction has finished, Copy, Save, Save as, Upload and Pin to screen are refused with a notice, so the image cannot leave without its boxes; try again when the result is there. If you move or enlarge the selection meanwhile, the boxes still cover the pixels that were read and the notice asks you to run it again for the rest. Both need a Windows text recognition language: install one under **Settings › Time & language › Language & region**; without one a dialog tells you so. While a text box is open, Ctrl+T, Ctrl+Shift+C and Ctrl+Shift+R commit the text first, so it is included. Recognition runs locally with Windows.Media.Ocr and reads the image as exported, so redactions and blur you already applied are respected. It reads what it can recognize: always check the result, and add a Redact box for anything it missed. Phone numbers are 7–13 digits, or up to 15 with a leading `+`, `00` or a parenthesised area code, and may include spaces, dots and dashes; an extension (x12, ext. 12) is covered with its number, and numbers in comma-separated lists are found too. Slanted text gets an upright box around it. Dates, times such as 09.00-18.00, year ranges such as 2019-2024, prices and version numbers are left alone. Redaction errs on the side of privacy: other long digit sequences that look like phone numbers (order numbers, IBAN or card number groups, and amounts written in groups of three digits, such as 100 000 000 or the last nine digits of 1 234 567 890, the way many countries write phone numbers) are covered too. Press Ctrl+Z to remove all the boxes at once, or select one and press Delete.

**Redact** replaces covered pixels opaquely and is drawn after other annotations. Blur and highlighter are visual effects, **not** secure redaction. Inspect the image before sharing sensitive material.

### Keyboard

| Shortcut | Action |
|---|---|
| Capture shortcut (default PrintScreen) | Start a capture after the configured delay |
| V / R / E / A / L / P / T / H / N / B / M | Select, frame, ellipse, arrow, line, pen, text, highlighter, numbered step, blur, opaque redaction |
| I | Pick color: click a pixel of the capture to copy its `#RRGGBB` code; the magnifier shows it beforehand (needs a selected region; Esc goes back to the previous tool) |
| Ctrl+A | Select the whole monitor under the pointer (in a text box: select all its text) |
| Ctrl+C or Enter | Copy the selection |
| Ctrl+S / Ctrl+Shift+S | Save / Save as |
| Ctrl+U | Upload and copy the link (first use: Cloudflare setup) |
| Ctrl+T | Pin the selection to the screen |
| Ctrl+Shift+C | Copy the text in the selection |
| Ctrl+Shift+R | Redact emails and phone numbers in the selection |
| Ctrl+Z / Ctrl+Y or Ctrl+Shift+Z | Undo / redo (in a text box: its typing, word by word) |
| Ctrl+, | Settings |
| F10 or Apps | Menu of every command, including Save as and Select the whole monitor; it also works before a region is selected |
| Tab / Shift+Tab | Select the next / previous drawing in the selection, in the order they were added; the keys below, the color and the line width then apply to it |
| Delete or Backspace | Delete the selected annotation |
| Arrow keys / Shift+arrows | Move the selection or object by 1 / 10 pixels (Blur and Redact boxes stay where they are when the selection moves) |
| Ctrl+arrows | Resize the selection when no object is selected |
| Shift while drawing | Square rectangle/redaction, circle; 45° arrow and line angles |
| Esc or right-click | Cancel the stroke or drag in progress (the only key that works until the mouse button is released), then the current edit, deselect, clear the selection, or close the editor |
| Ctrl+Z after clearing | Restore the selection and drawings that Esc or a new region discarded, as long as nothing was drawn or changed in the new region. Ctrl+Y then redoes steps of the restored drawings; it does not bring the new region back |

Esc pressed together with Ctrl, Alt or Win stays with Windows, so Ctrl+Shift+Esc opens Task Manager while the editor is open or a capture waits.

The editor takes keys only while it is in front: Start, the emoji panel (Win+.), clipboard history (Win+V) and other apps get theirs. Holding a key down repeats only the arrows, Backspace, Delete, undo and redo; every other command runs once per press.

If a display is connected, disconnected or changes its resolution while the editor is open, the editor stays over the area it captured, with everything you selected and drew, and a notice says so. The screenshot does not change; press Esc to close the editor and capture again.

While editing text, Enter commits and Shift+Enter starts a new line; Ctrl+C, Ctrl+S and Ctrl+U commit before exporting. Click inside the text to move the caret (Shift-click or drag selects), Ctrl+Left/Right jump by word, Ctrl+Backspace/Delete delete a word and Ctrl+X cuts. Up/Down move between lines (Shift extends the selection) and Home/End go to the start and end of the current line. With the Text tool, clicking existing text edits it. Text can have several lines, up to 16 KiB; pasted line breaks are kept and tabs become four spaces. Undo in a text box goes back one word at a time, or to the last pause of a second or more, down to the beginning of the edit. **Ctrl+B**, or the *Text background* button next to the color and width controls, puts the text on a rounded box filled with the active color; the text turns black or white to stay readable. It works while typing, with the Text tool active and on a selected text (one undo step), and the choice is remembered for new text. The toolbar is icon-only; hovering shows each tool's full name and shortcut. Toolbar buttons act when released, so dragging off a button cancels it. A plain click outside the selection only deselects; with **Select/move** active, dragging there starts a new region (the drawing tools ignore presses outside the selection). The color square shows the active color and opens the Windows color picker. The compact line-width button opens a wheel underneath for **1–64 px** (click a row, drag or scroll it, use the arrow keys, or type a number and press Enter; a Ctrl shortcut closes it and runs). The active and custom colors persist.

## Settings

Settings is a compact Windows 11 dialog with tabs on top and its own taskbar button, like the Cloudflare window:

- **General** — capture shortcut, delay, theme (system, light, dark), language (Windows language, English, Türkçe; it applies as soon as you pick it, and Cancel restores the previous one), start with Windows, save notification.
- **Saving** — folder, PNG or JPEG, JPEG quality.
- **Editor** — a 20-color palette plus a custom color, line width 1–64 px, window snapping, close after an action.
- **Sharing** — Cloudflare connection status and the Cloudflare window.
- **Updates** — automatic checks (at launch, then about once a day) and a manual check with inline progress.

Record a shortcut with Ctrl/Alt/Shift/Win plus a letter, digit, F1–F24 or PrintScreen; bare PrintScreen also works. Recording ends when you click elsewhere; Tab and Enter keep working. The pressed keys go only to Settings, also when another app uses them; only combinations with Win keep their meaning in Windows, except those with PrintScreen. A combination already taken by Windows or another app, one that types a character (Shift+letter or digit), or one reserved for editing (Alt+F4, Ctrl+C/V/X/Z/Y/A/S, Ctrl+Alt+letter or digit), is reported under the button and the current shortcut is kept. A Shift+letter or digit shortcut saved by an earlier version keeps working, and Settings explains what it costs. When the saved shortcut is not active, Settings says so and why. If the shortcut is unavailable at startup, the app offers Ctrl+Shift+S for that session. Saving Settings tries the shown shortcut again when it is not the active one, for example after you closed the app that held it. **Start with Windows** keeps an existing startup entry that points to a program that still exists, so running a portable copy does not redirect the startup of an installed one. Controls, scroll bars and menus follow the light or dark theme.

**PrintScreen and the Snipping Tool.** Windows has its own option that opens the Snipping Tool with PrintScreen. isolmaSS takes the key first, but Windows does not let it see keys pressed while an app that runs as administrator, such as Task Manager or an installer, is in front. The Snipping Tool can then open instead. While that option is on and PrintScreen is your shortcut, **General** shows a note with **Turn off in Windows**; while it is off, **Turn on in Windows** brings it back. The button changes the Windows setting at once, whether or not you save Settings afterwards. If a shortcut still does nothing over such an app, bring another window to the front or capture from the tray icon.

**Start with Windows** is off until you choose it. After your first screenshot that was copied, saved or uploaded, a notification offers it once; clicking it asks for your decision, and ignoring it changes nothing.

**Accessibility.** Settings and the Cloudflare window use the colors of a Windows contrast theme and follow the Windows text size, also when you change them while the window is open. The text size applies as far as the window fits the width of the screen. A window that is too tall for the screen scrolls with the mouse wheel, the scroll bar and Page Up, Page Down, Home and End, and the control that you reach with Tab scrolls into view. In the editor, Tab selects the drawings and F10 opens every command as a menu; screen readers read out the notices, including which drawing Tab selected.

Ctrl+Tab and Ctrl+Shift+Tab switch tabs in Settings and in the Cloudflare window. The tray icon's tooltip shows the capture shortcut. The tray menu offers **Take screenshot** (the default, also on left-click), **Capture last region**, **Copy last link**, **Retry failed upload**, **Go to the pin** and **Close all pins** (each only while it applies), **Settings**, **Screenshots folder**, **Check for updates**, recent captures and **Quit isolmaSS**; opening Settings while it is already open brings that window forward. No capture starts while Settings or another isolmaSS dialog is open: the capture shortcut and a click on the icon bring that window to the front instead. Clicking the *Screenshot saved* notification opens the folder with the file selected.

## Updates

Update checks read the public releases of this repository, [`isolmaz/isolmaSS-app`](https://github.com/isolmaz/isolmaSS-app/releases). Versions up to 0.6.0 checked a release repository that is no longer public and report *HTTP 404*; install the latest version from the [download page](https://ss.isolmaz.com/download) once and updates work again. With automatic checks on, the app checks at launch and about once a day while it runs, also after the computer slept; a check that fails, for example without a network, is repeated after about 15 minutes. An automatic check announces a newer release with a tray notification; click it to open the prompt, or use **Check for updates** in the tray menu or Settings at any time. The prompt offers **Install / Release notes / Later / Skip this version** and never opens over the editor; nothing installs without your choice, and a skipped version is offered again only by a manual check. Installation waits for any open editor, Settings window, running upload or running save, verifies the installer's publisher signature again, closes the app, installs and restarts it. The installer keeps a rollback copy until the new version passes a startup check. A portable copy never installs updates itself: it announces each newer version once, and its prompt offers **Open download page / Later / Skip this version**; the page has the new ZIP and the release notes. An installed and a portable copy share their settings, so a version skipped in one is skipped in both. The signature is application-level: Windows SmartScreen may still warn, and the app never bypasses that warning. Portable ZIPs are for manual use and do not update an installed copy. See [SECURITY.md](../SECURITY.md) and [DISTRIBUTION.md](../DISTRIBUTION.md).

## Install and uninstall

Setup installs for the current user, without administrator rights. It needs 64-bit Windows 10 version 1809 or later, or Windows 11; a PC with an Arm processor needs Windows 11. If isolmaSS is running, setup closes it when the installation starts, and the last page offers to start it again. Setup asks before it replaces a newer version with an older one, and it repairs an installation that was interrupted.

If an update fails, a message tells the reason. The version that is in place starts again when you close the message.

Uninstall isolmaSS in **Windows Settings › Apps**. This always removes the program, downloaded updates and temporary copies of screenshots. Your settings, Cloudflare connection keys and logs are kept unless you choose to remove them too. Saved screenshots and the Worker in your Cloudflare account stay, and existing links stay online until they expire. To manage them later, install the app again and reconnect to the same Worker; to take them offline, see [Remove everything](CLOUDFLARE.md#remove-everything).

`isolmass --fix-printscreen` turns off the Windows option that opens the Snipping Tool with PrintScreen, like the button in [Settings](#settings). Uninstalling does not turn it on again. To restore it, use **Turn on in Windows** in Settings › General, or open **Windows Settings › Accessibility › Keyboard** (in Windows 10: **Ease of Access › Keyboard**) and switch on the option for using the Print screen key to open screen capture. It is the value `PrintScreenKeyForSnippingEnabled` (1 = on) under `HKEY_CURRENT_USER\Control Panel\Keyboard`.

## Files and privacy

- Screenshots: the Windows Pictures folder → `Screenshots` by default. If OneDrive backs up Pictures, it syncs them as well.
- Settings: `%APPDATA%\isolmaSS\settings.json` (at most 64 KiB, validated, saved atomically under a cross-process lock). It holds the Worker address but **no key or token**.
- Worker keys and the optional image password: `%LOCALAPPDATA%\isolmaSS\cloud-credentials.bin`, encrypted for the current Windows user with DPAPI.
- Upload staging: an encoded copy of the selection in `%TEMP%\isolmaSS\upload`, deleted when the upload card closes. A copy left there because the app was ended, or because a failed upload could not be saved when it quit, is removed by the same 24-hour sweep as the drag copies.
- Drag staging: the first drag from an upload card copies the uploaded image to `%TEMP%\isolmaSS\drag` so a drop target can read it. If nothing accepted a drop, the copy is deleted when the card closes. After an accepted drop it stays for up to a day, because a web page may read the file only when you submit its form. Files in that folder older than a day are swept at startup and after each card closes.
- Text recognition and pins keep their pixels in memory only; nothing is written or sent.
- Diagnostics: `%LOCALAPPDATA%\isolmaSS\logs\diagnostic.log` (rotated near 1 MiB). No pixels, annotation text or keystrokes, no Cloudflare account names and no Worker address; errors may include local paths. A crash leaves a line with the app version, thread and source code location.
- Update downloads: `%LOCALAPPDATA%\isolmaSS\updates`, kept only until the next launch, which deletes installers for the running or older versions and interrupted downloads.

A single setting that this version cannot use, for example a tool that only a newer version has, takes its default and leaves the others alone. Its stored value stays in the file until you change that setting, so a newer version finds it again. A settings file that is not readable at all is copied to `settings.corrupt.json` before defaults are used; only that one backup is kept, and older timestamped `settings.corrupt-*` copies are removed. Exported PNG/JPEG and clipboard images are opaque. Save as replaces a file only after encoding and flushing succeed.

## Build and command line

Windows x64, the Windows SDK / Visual Studio C++ Build Tools, Rust **1.98.0** and NSIS **3.10** are required. `Cargo.lock` pins dependencies.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1   # fmt, clippy, Worker syntax
cmd /c package.bat
```

`package.bat` checks versions, size budgets and the NSIS version. Set `ISOLMASS_BUILD_DIR=target\release-candidate` while `target\release\isolmass.exe` is running. Local verification is fmt, Clippy and the Worker syntax check; tests run in GitHub Actions, which also tests an unsigned installer but never publishes one. `release.bat` needs the publisher's non-exportable signing key. Release steps: [DISTRIBUTION.md](../DISTRIBUTION.md).

Command line: `--capture-once` (editor without the tray; waits for an upload card or a pin to close), `--settings`, `--check-update`, `--verify-update PATH`, `--benchmark N`, `--fix-printscreen` ([how to undo it](#install-and-uninstall)) and `--help`. `--smoke-test` needs an interactive desktop and **changes the clipboard**.

Automated tests do not cover the interactive UI. Before a release, check by hand: both themes and both languages, DPI scaling, every tool and export path, tray and Settings flows, the upload card, pins and dragging, text recognition, an interactive setup and an update from the previous release in an isolated Windows profile, and Cloudflare setup, upload, reconnecting, repairing the connection and deleting the Worker with a real account. MIT license: [LICENSE](../LICENSE); dependencies: [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

