# Branding assets

The files are copyright Th3 A6add0n and are not covered by the MIT licence
unless the author decides otherwise. They are used locally by the app; nothing
is loaded from a remote server. All marks are outlined paths: no SVG contains a
text element or an embedded raster image.

| File | Shows | Use for |
|---|---|---|
| `svaraflow-logo.svg` | Gradient dark rounded-square tile with the white waveform and pink playhead pin | Primary app logo: 32 px title-bar slot and 128 px Home |
| `svaraflow.svg` | The same tile with the "SvaraFlow" wordmark inside it | Compact single-asset lockup where no separate wordmark is shown |
| `svaraflow-logo-black.svg` | Black rounded-square tile with the teal and pink mark | Solid-tile icon on light surfaces |
| `svaraflow-logo-white.svg` | White rounded-square tile with the pink and teal mark | Solid-tile icon on dark surfaces or where a white tile is wanted |
| `svaraflow-transparent-dark.svg` | Transparent background, mark tuned for dark surfaces | Overlay on `--bg` and other dark surfaces |
| `svaraflow-transparent-light.svg` | Transparent background, mark tuned for light surfaces | Overlay on light surfaces and light previews |
| `svaraflow-wordmark.svg` | Outlined "SvaraFlow" wordmark in the brand gradient | Header wordmark |
| `svaraflow-full.svg` | Horizontal logo-plus-wordmark lockup | Wide placements such as the README and About screens |
| `app/src-tauri/icons/icon.ico` | Windows application icon | Tauri window, taskbar and installer icon |

The ICO has six 32-bit frames: 16, 32, 48, 64, 128 and 256 px. At 16 to 32 px
the waveform bars merge into one shape and the detail is lost; a simplified
small-size variant is a later design task. No other icon sizes are generated
yet; that needs the Tauri CLI (T3.1).
