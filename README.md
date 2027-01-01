<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Paper: Fill, sign, redact and edit PDFs with offline OCR"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Paper</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Paper/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Paper/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Paper/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Paper/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

Fill, sign, redact and edit PDFs with offline OCR.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Paper/releases/latest/download/Paper-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Paper/releases/latest/download/Paper-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Paper/releases/latest/download/Paper-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Paper/releases/latest/download/Paper-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Paper** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Paper.exe`. Keep `rusty-paper-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Paper.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Paper-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Paper/releases/latest/download/SHA256SUMS.txt) from the same release.

## Using Paper

1. Choose **Open PDF…** (Ctrl+O), drop **one PDF** on the window, or send one local PDF from Rusty Hub. The equivalent handoff is `Paper.exe --handoff "C:\Documents\form.pdf"`. Workset inputs follow the same one-file rule.
2. Use **Form fields** for an interactive form or **Fill & edit** for a printed form or scan. **Sign**, **Redact**, **Read text** and **Pages** all operate on the same document.
3. Choose **Save a copy** (Ctrl+S). Review the pages, choose an output format, then **Choose new PDF…**. Use a new filename. Paper never overwrites the original or another existing file.
4. Reopen the saved copy in a PDF viewer and check every page before sharing. Save while you still have the original session open if you want to make more versions.

Editing is in memory. Opening a different PDF replaces the session; **Ctrl+W** closes the document and clears its signature pad and OCR results. There is no project or automatic recovery file. Saving a flat copy does not make its marks editable when you reopen it.

### Navigate, zoom and undo

- Use the page arrows, type a page number or press **Page Up / Page Down**. In **Pages**, double-click a thumbnail to edit it.
- Use the mouse wheel over the document or the zoom buttons. **100%** means fit to the panel. Pan by right-dragging or holding **Space** while dragging. **Fit whole page** resets the view.
- Choose **Select**, right-click or press **Esc** to leave a drawing tool. Drag a mark to move it, pull its lower-right handle to resize, or expand **Position & size** to enter exact values in points (72 points per inch).
- With a mark selected, arrow keys nudge it, **Ctrl+D** duplicates it and **Delete** removes it. **Marks on this page** helps select small or overlapping marks.
- Use the top undo/redo buttons or **Ctrl+Z / Ctrl+Y** outside text inputs. Paper holds up to 80 undo steps; consecutive typing can form one step. Undo changes the current session, not files already saved.
- **Ctrl+B** collapses the sidebar. Switch light/dark appearance at the bottom of the sidebar. **Ctrl+Alt+J** opens Worksets and the searchable offline guide.

### Fill an existing PDF form

In **Form fields**, click a blue outline or find a field by name. Type in the panel, toggle a check box, choose a radio option or pick a list entry. **Next field** moves through the document. **Reset** restores the field's original value. Widgets linked to the same field share one value, including on duplicate pages.

Paper reads standard AcroForm text, checkbox, radio and single-choice widgets. Required flags are reminders, not validation. Password, file-upload, read-only, push-button, certificate, multi-select and nonstandard widgets may be unavailable. Paper does not run form scripts, calculations, submit actions or dynamic XFA layouts. The preview uses simplified field appearances; review alignment and text size. Use manual tools if no usable fields appear.

### Fill a scan or edit a page

- Choose **Text**, click a starting point or drag a box, then type in the right panel. Change font size, bold and ink color. Text shrinks to fit; enlarge the box for multiple lines.
- **Replace** puts text on a white background. Drag across the old wording, then enter the correction. An empty replacement leaves a white patch. This is a visual correction, not native PDF text reflow. Use **Redact** for sensitive information.
- **Check** and **Cross** place marks by click or drag. **Highlight** tints a rectangle yellow. Draw with **Pen** to add freehand strokes. A highlight is not a redaction.
- The page remains the Windows PDF rendering underneath your edits. Paper does not edit existing vector paths, extract font programs or reflow the source document. Text uses installed Segoe UI or Arial. Check non-Latin characters, complex scripts, unusual rotations and tight boxes carefully.

### Sign visually

Draw in the white signature pad with a mouse or pen. **Undo stroke** removes the last line; **Clear** resets the pad without removing placed copies. Choose ink and stroke width, then **Place signature**. Click to stamp it or drag a box to fit it. Select the placed signature to adjust its position, size or color. Use **Place signature** again to reuse the drawing on another page.

**This is a visual mark, not a digital certificate, identity verification, timestamp or tamper seal.** Paper neither creates nor verifies cryptographic signatures. A flattened copy of a signed PDF does not preserve its digital signature, even if a visible signature image remains. Use a certificate-signing application when certification is required.

### Redact sensitive information

1. On **Redact**, choose **Draw box** and drag over the entire sensitive area. Zoom in first and leave a margin around letters, edges and background shadows.
2. Use **Select** to move or resize a box. **Review every box** jumps to each redaction. Check other pages, repeated form values and duplicates separately. A redaction affects only its own rectangle on its own page.
3. Choose **Save a copy**. Any redaction forces a **Flat PDF**. Confirm after reviewing the boxes, save under a new name and inspect that copy before sharing.

**Only the exported flat PDF is redacted.** Before export, boxes can be moved, deleted or undone. Paper rasterizes every output page, applies edits and finally replaces all pixels inside the marked rectangles with solid black. It writes a new PDF containing only losslessly compressed page images and the instructions needed to display them. It does not copy source PDF objects, hidden text, previous revisions, OCR results, metadata, annotations, form values, layers, scripts or attachments. There is no removable black annotation revealing the original text underneath.

Visible information outside the rectangles remains visible. OCR can miss, split or misplace words. Paper cannot infer whether all sensitive material is covered, erase the source, scrub backups or remove previously exported text or clipboard contents. Never distribute the original or an earlier copy by mistake.

### Read, find and correct text with Windows OCR

- In **Read text**, choose the Windows default or an installed OCR language, then **Read page** or **Read all**. Recognition uses the current rendered pages, including edits and black boxes. It runs locally, without a cloud service.
- **Copy page text** copies the current result. **Save text…** creates a separate UTF-8 text file in document order, with page breaks, for **only the pages already read**. The PDF does not acquire a hidden search layer. Editing a page invalidates its OCR result; read it again when needed.
- Search with **Ctrl+F** in this panel. Use the arrows to inspect matches. Search is case-insensitive within a recognized line. Partial matches select entire words. **Replace this area** creates a white-backed editable text box. **Redact one** or **Redact all** proposes black boxes around matches; check them manually before saving.
- If recognition is unavailable, install the appropriate OCR language capability in Windows language settings and restart Paper. For poor results, correct orientation in **Pages**, select the correct language and check the scan quality. OCR is approximate, especially for handwriting, tables and small print.

### Arrange pages

Drag a thumbnail onto its new position, choose **Earlier** or **Later** (Ctrl+Left / Ctrl+Right), or enter a destination number and choose **Move here**. **Reverse order** reverses the entire document. Rotate left or right in quarter turns; marks and form fields follow the page.

Select **Add blank** to insert a matching sheet, A4 or US Letter after the selected page. **Duplicate** copies a page and its current edits. **Delete** removes it from the copy; the last remaining page cannot be removed. **Stamp page numbers** adds ordinary text marks using the current order. Apply it after arranging pages; numbers do not update automatically.

### Choose an output and protect your original

- **Flat PDF** is the default. It includes manual marks, filled fields, signatures, redactions and page changes as rendered images. Original selectable text, interactive controls, links, accessibility structure, bookmarks and attachments are not retained. Choose 120, 180, 240 or 300 dpi, up to 4,096 pixels per side. Higher settings can create large files.
- **Interactive form** is available only for field changes on the original, unrotated, unmodified page sequence. It updates the real widget values and appearances and keeps the original PDF's other contents, including potentially sensitive hidden data. It is **not sanitized** and is never used for redactions. Manual edits, page changes and detected signed or XFA documents require a flat copy.
- The snapshot opened by Paper is used for preview, OCR and saving, even if the disk file later changes. Saving writes a pending file in the chosen folder, then publishes it without replacing existing files. **Cancel** stops at a processing boundary; a Windows render or OCR call already in progress may take a moment to return.

### File limits and privacy

Open a regular, unencrypted PDF up to 128 MiB, with 1–500 pages and at most 5,000 visible widgets. Page sides must be 12–14,400 points with an aspect ratio between 1:10 and 10:1. Paper allows 2,000 manual marks per page and 4,000 characters per text entry, subject to any smaller field limit. Added compressed image data is limited to 384 MiB. Lower the output resolution or remove unnecessary pages if this limit is reached.

Rendering uses the Windows PDF engine. Damaged, encrypted or unsupported documents may fail to open. If a preview omits content, differs from the source application or displays a font incorrectly, do not rely on the exported copy. Re-export the original in its authoring application first.

Paper keeps document data, undo history, recognition results and signature strokes in memory during the session. Files you save, clipboard data you copy and workset paths are separate. Appearance and worksets live in `%LOCALAPPDATA%\Rusty\Paper.WinUI`. Treat the original, copies, text exports and clipboard as sensitive when applicable.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Paper.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyPaper.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Paper.exe` in the build output. Keep `rusty-paper-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust with the MSVC toolchain, Visual Studio C++ build tools and the Windows SDK. Run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`.

For a native WinUI build, run `.\release.ps1 -Architecture x64` or `.\release.ps1 -Architecture arm64` with the corresponding Rust target and MSVC libraries installed. Run tests on the target architecture when cross-compiling.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
