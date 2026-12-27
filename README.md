# isolmaSS

[![CI](https://github.com/isolmaz/isolmaSS-app/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/isolmaz/isolmaSS-app/actions/workflows/ci.yml)

**Screenshot, mark up, share a link — from your own Cloudflare account.**

A small, free Windows screenshot editor. Press PrintScreen, draw on the capture, press Ctrl+U, and about a second later a share link is on your clipboard. The image goes only to a private Worker in **your** Cloudflare account, never to someone else's server.

**[Download for Windows 10/11](https://github.com/isolmaz/isolmaSS-app/releases/latest/download/isolmass-setup.exe)** · [Portable ZIP](https://github.com/isolmaz/isolmaSS-app/releases/latest/download/isolmass-portable-windows-x64.zip) · [Website](https://ss.isolmaz.com) · Version **0.10.0**

## Why isolmaSS

- **Your links stay yours.** Sharing runs on a Worker the app installs in your own Cloudflare account; Cloudflare's free plan is enough. There is no isolmaSS server, account, advertising or analytics.
- **You stay in control.** Delete any link from the app, add a password or an expiry to a single upload, and set limits and how long images are kept.
- **Fast.** PrintScreen → drag → Ctrl+U. The link is copied before you switch windows.
- **Drawings stay editable.** Every arrow, frame, line, ellipse or text remains an object you can move, resize, recolor or delete.
- **Tiny and native.** One ~1.4 MB Windows program, light and dark themes, English and Turkish, signed updates. Open source (MIT).

## Share from your own Cloudflare

Ctrl+U uploads the capture to your Worker and copies the link. Anyone you send it to can open it in a browser. The share page has **Download**, **Open original**, **Copy link** and a **Report** button that opens Cloudflare's abuse form, plus a **Get isolmaSS** button for the recipient. A password-protected link shows the same page once it is unlocked.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/share-dark.gif">
  <img src="docs/media/share-light.gif" alt="Uploading with Ctrl+U, then the share page in a browser">
</picture>

The Cloudflare window shows your Worker's usage, warns when a limit is near, sets your limits and lists your images. Deleting an image stops its link at once.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cloudflare-dark.gif">
  <img src="docs/media/cloudflare-light.gif" alt="Cloudflare window: usage, limits, and deleting an image">
</picture>

**Setup is a one-time wizard.** The first upload asks you to sign in to Cloudflare in your browser and approve two permissions; the app then creates the Worker for you. You don't paste keys or use a command line. Passwords for new uploads, upload and storage limits, and automatic expiry are built in. Details: [docs/CLOUDFLARE.md](docs/CLOUDFLARE.md).

**How long links last.** By default an image and its link are deleted after 30 days, or earlier once 50 newer images have been uploaded. Change both under **Limits** in the Cloudflare window, or give a single upload a shorter expiry or its own password with **Upload with password or expiry…** in the editor's command menu (F10). The image list shows when each link expires.

**New computer, or no longer needed?** Setup finds the Worker you already have and reconnects to it, with all images and links. **Delete Worker** in the Cloudflare window takes everything offline; [Remove everything](docs/CLOUDFLARE.md#remove-everything) lists all steps. Uninstalling or disconnecting alone leaves your links online until they expire.

When the upload card says *Uploaded · link copied*, you can **delete the image again** right there, or **drag it from the card** into a chat, a browser upload field or Explorer: the drop receives the image as a file, and text fields receive the link. If an upload fails, the card keeps the screenshot until you choose **Try again** or **Save**.

## Capture

PrintScreen freezes every monitor; drag a region or click a window. **Ctrl+A** selects the whole monitor under the pointer. **Capture last region** in the tray menu reopens the editor on the region you last copied, saved, uploaded or pinned, until the app quits, and **Take screenshot in 3 seconds** gives you time to open a menu first.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/capture-dark.gif">
  <img src="docs/media/capture-light.gif" alt="Dragging a region over a note window and resizing it">
</picture>

## Annotate

Ten tools, each with a one-letter shortcut: frame, ellipse, arrow, line, pen, highlighter, text, numbered steps, blur and opaque redaction. Color and line width (1–64 px) sit in the toolbar, and the editor remembers them. **I** picks a color: click any pixel of the capture and its `#RRGGBB` code is copied. A magnifier shows the pixels around the pointer, here and while you select a region. Its zoom can be changed or switched off in Settings; the color picker always shows it.

Text can have several lines (**Shift+Enter** adds a line break, Enter finishes) and an optional filled background box (**Ctrl+B**), so a caption stays readable on a busy screenshot.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/annotate-dark.gif">
  <img src="docs/media/annotate-light.gif" alt="Frame, text with a background box, arrow, ellipse and numbered steps">
</picture>

## Edit after drawing

Press **V** and click any drawing, or go through them with **Tab**; then drag it, drag its handles, nudge it with the arrow keys or press Delete. Ctrl+Z brings it back. The selection box sits outside thick strokes instead of cutting through them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/edit-dark.gif">
  <img src="docs/media/edit-light.gif" alt="Selecting, moving and resizing an arrow and a frame, deleting and undoing">
</picture>

## Hide sensitive details

Blur is only a visual effect. For secrets use **Redact** (M): it replaces pixels with solid ones and is applied last, so nothing shows through in the exported image. Redact and Blur boxes stay on the pixels they cover when you move the selection.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/redact-dark.gif">
  <img src="docs/media/redact-light.gif" alt="Ctrl+Shift+R covering the email and phone, redacting the API key and blurring the message">
</picture>

**Ctrl+Shift+R** finds email addresses and phone numbers in the selection and covers each with a Redact box, as one undo step. It errs on the side of privacy and also covers other long digit sequences that look like phone numbers, such as order numbers; Ctrl+Z undoes it, or delete a single box. Copy, Save, Upload and Pin are refused until it has finished. Check the result: text recognition can miss what it cannot read.

## Copy text from an image

**Ctrl+Shift+C**, or the **Copy text** button beside **Copy** in the editor, reads the text in the selection and copies it to the clipboard. Recognition runs on your computer with Windows' built-in text recognition, so nothing is sent anywhere; Windows needs a recognition language installed. A notice in the editor confirms the copy (the editor closes afterwards if **Close the editor after copying or saving** is on). It reads the image as exported, so redactions you already drew stay hidden.

## Pin to screen

**Ctrl+T** keeps the selection on the desktop in a small always-on-top window, handy as a reference while you work in other apps. Drag it to move it, scroll to zoom (25–400 %), double-click or press Esc to close, and right-click for Copy, Save as and Close. The tray menu gives a pin the keyboard and closes all pins. A pin lasts until you close it or quit the app.

## Shortcuts

| Key | Action |
|---|---|
| PrintScreen | Capture (configurable; [if the Snipping Tool opens instead](docs/GUIDE.md#settings)) |
| V R E A L P T H N B M | Select, frame, ellipse, arrow, line, pen, text, highlighter, steps, blur, redact |
| I | Pick a color from the capture and copy its hex code |
| Ctrl+A | Select the whole monitor under the pointer |
| Ctrl+C / Enter | Copy (optionally also saves in Settings) |
| Ctrl+S / Ctrl+Shift+S | Save / Save as |
| Ctrl+U | Upload and copy the link |
| Ctrl+T | Pin the selection to the screen |
| Ctrl+Shift+C | Copy the text in the selection |
| Ctrl+Shift+R | Redact emails and phone numbers |
| Shift+Enter / Ctrl+B | In a text box: new line / toggle the background box |
| Ctrl+Z / Ctrl+Y or Ctrl+Shift+Z | Undo / redo |
| Tab / Shift+Tab | Select the next / previous drawing |
| Delete | Delete the selected drawing |
| Arrow keys | Nudge the selection or drawing (Shift: 10 px) |
| F10 or the ⋯ button | Menu of every command |
| Esc or right-click | Step back or close |

All shortcuts, settings and file locations: [docs/GUIDE.md](docs/GUIDE.md). The interface follows the Windows display language (English or Turkish) and can be changed in Settings.

## Privacy

- Copy and Save never send anything. Upload goes only to the Worker in the Cloudflare account you chose.
- Text recognition (Copy text, Redact emails and phone numbers) runs locally in Windows; the image never leaves your computer for it.
- Worker keys are encrypted with Windows DPAPI; the Cloudflare sign-in token is never stored and is revoked when setup ends.
- The default save folder is in your Windows Pictures folder. If OneDrive backs up that folder, it syncs your screenshots as well; to keep them on this PC, choose a folder in Settings that OneDrive does not back up.
- At startup and about once a day, the app asks GitHub for the newest release, so GitHub sees your IP address; turn off **Check for updates automatically** in Settings to stop this.
- Updates install only with your consent and only if the publisher signature verifies. See [SECURITY.md](SECURITY.md).

## Build and contribute

Windows x64, Visual Studio C++ Build Tools, Rust 1.98.0 and NSIS 3.10.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1   # fmt, clippy, Worker syntax
cmd /c package.bat
```

Tests are not run locally: GitHub Actions (`.github/workflows/ci.yml`) runs fmt, Clippy, tests, the Worker checks, a build and an installer test on every push to `main` and every pull request. Pull requests run the tests of the changed modules and of those that use them, `main` runs all tests, and the **Release check** workflow adds coverage before a release. Release packages, signing and releases stay local. See [CONTRIBUTING.md](CONTRIBUTING.md).

```text
src/          Rust app: capture, overlay editor, toolbar, annotations, settings, tray, updater, upload
cloudflare/   The per-user share Worker (SQLite Durable Object)
scripts/      Local checks, CI tests, release packaging and update signing
resources/    Icon, manifest, pinned update public key
docs/         Guide, Cloudflare reference, README media
```

[CONTRIBUTING.md](CONTRIBUTING.md) · [DISTRIBUTION.md](DISTRIBUTION.md) (releases) · [MIT License](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)
