# Vault Peek

A read-only Windows viewer for game development assets. Open a texture, mesh, audio clip, font or text file and browse its neighbors without launching an editor.

[Русский](README.ru.md)

![Vault Peek with a generated copper texture and its file strip](assets/preview-en.png)

## Why Vault Peek

- Preview assets from the command line, the native picker, Windows Open with, or by dropping a file or folder.
- Inspect texture channels, DDS mips, HDR exposure and pixel values in the same window.
- Browse the folder by name, format, size or date. Image thumbnails load as they enter the strip and are cached in the app's data folder.
- Drop several files or folders to build a list, one after another. Each tile has a small cross to remove it, and Clear empties the list.
- Runs in its own native window (the WebView2 runtime that ships with Windows), with no browser and no console. The viewer reads asset files and stores its own preferences and cache under %LOCALAPPDATA%\VaultPeek.

## Formats

| Files | Preview |
| --- | --- |
| PNG, JPEG, WebP, BMP, GIF, TGA, ICO, TIFF, DDS, EXR, HDR, PSD | Zoom, pan, RGBA channels, pixel coordinates, tiled view, GIF playback, HDR exposure, DDS mips and faces. PSD uses the flattened composite. |
| glTF, GLB, binary FBX, OBJ, STL, ASCII PLY | Orbit and fit, lit, matte, wireframe, normals, UV checker when UV data is available, grid, axes and bounds. glTF and FBX show base-color materials and textures (FBX: embedded or neighbouring files, node transforms applied, no skins or animation). |
| WAV, FLAC, MP3, Ogg Vorbis | Waveform, seek, volume and loop. Playback uses the browser's supported media codecs. |
| TTF, OTF, WOFF2 | Editable sample, font metadata and character map. |
| JSON, XML, TOML, YAML, INI, CFG, LOG, TXT, MD, GD, CS, LUA, SHADER | First 512 KiB with line numbers and light highlighting. |
| Other files | Metadata and the first 4 KiB in hex. |

## Quick start

Run VaultPeek-Setup-v1.0.exe. It installs for the current user without administrator rights, adds a Start menu entry (pin it to the taskbar from there) and, if you keep the option ticked, an "Open in Vault Peek" item in the right-click menu for models and DDS textures. Or extract VaultPeek-v1.0-win64.zip and run VaultPeek.exe. Pass a file or folder to open it directly. The folder picker selects the first supported file in natural name order.

```powershell
.\VaultPeek.exe .\example.dds
.\VaultPeek.exe --demo
.\VaultPeek.exe --serve-only --demo
```

With --serve-only, the process prints its local URL and skips the app window. The URL includes the token for the current session.

| Key | Action |
| --- | --- |
| Arrow keys, Home, End | Browse files |
| +, -, 0, 1 | Zoom, fit image, actual size |
| R, G, B, A | Toggle an image channel |
| F | Fit the model |
| I, H, ? | Toggle information, toggle controls, open shortcuts |
| Esc | Request viewer shutdown |

## Performance

On a Ryzen 5 5600, the synthetic 4096×4096 PNG decoded in 27.16 ms, the one-million-triangle GLB parsed in 84.12 ms, and the 2,000-file folder scanned in 2.48 ms. In headless Edge the warm PNG click took 880.80 ms to the first paint opportunity. The browser reached the strip in 632.10 ms and the first four thumbnails in 646.10 ms from navigation. See [DONE.md](DONE.md) for the full results and measurement boundaries.

```powershell
cargo test --release --test speed -- --ignored --nocapture
```

## Local access

The HTTP server listens on 127.0.0.1 and checks the Host header. The API and media routes require a per-session token. Media routes resolve catalog IDs issued by the application. The folder scanner skips Windows reparse points. Model resources are resolved within the model folder. Dropped files are read in place, nothing is copied. A dropped folder supplies its direct files. Use the folder picker when a model needs resources in subfolders. Keep the token-bearing URL within the current session.

## What it does not do yet

ASCII FBX, FBX skins and animation, binary PLY, full OBJ/MTL material rendering, advanced glTF material properties, rendered model thumbnails, sound-duration and font-sample thumbnails and Explorer spacebar integration are pending.

## Build

On Windows 10 or 11 with PowerShell 7, stable Rust, rustfmt, Clippy and MSVC Build Tools:

```powershell
pwsh -File .\scripts\build.ps1
```

The script verifies the source and packages the executable and licenses into dist\VaultPeek-v1.0-win64.zip. With Inno Setup 6 installed it also builds dist\VaultPeek-Setup-v1.0.exe. See [THIRD_PARTY.md](THIRD_PARTY.md) for the Windows dependency notices.

MIT © 2026 LemonART1. Support at support@vault3d.app.
