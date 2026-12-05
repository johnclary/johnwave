# Install the plugins

## Requirements

- macOS 11 or later, on an Apple Silicon (M1 or newer) or Intel Mac. The same download works on both.
- A plugin host (DAW) that loads VST3 or CLAP plugins
- If you're on another platform you'll need to build them yourself: see the [build](/README.md#build) instructions.

## Install

1. Head to the [releases](https://github.com/johnclary/johnwave/releases) page, and download the zip file from the latest release.
2. Unzip the file.

3. Open your plugin folders. In Finder, choose **Go** > **Go to Folder...** (`Shift`+`Cmd`+`G`) and paste: `~/Library/Audio/Plug-Ins/`. If the "VST3" or "CLAP" folder doesn't exist yet, create it (exact spelling, all caps).

4. Copy the files

   - `johnwave.vst3` -> `~/Library/Audio/Plug-Ins/VST3/`
   - `johnverb.vst3` -> `~/Library/Audio/Plug-Ins/VST3/`
   - `johncoder.vst3` -> `~/Library/Audio/Plug-Ins/VST3/`
   - `johnwave.clap` -> `~/Library/Audio/Plug-Ins/CLAP/`
   - `johnverb.clap` -> `~/Library/Audio/Plug-Ins/CLAP/`
   - `johncoder.clap` -> `~/Library/Audio/Plug-Ins/CLAP/`

5. Allow the plugin to run (see the next section). This step is needed because the plugins are not yet signed with an Apple Developer certificate.

6. Restart your DAW, or rescan plugins.

### Allow the plugin to run — IMPORTANT

macOS marks downloaded files as "quarantined", and may block the plugin or your DAW may silently fail to load it. To clear this, open Terminal (Applications > Utilities > Terminal) and paste these two lines:

```shell
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/john*.vst3
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/CLAP/john*.clap
```

Press Return after each. No output means it worked. Then restart your DAW.

## Troubleshooting

> Plugin doesn't show up

- Check the files are in the exact folders above,
  not inside an extra subfolder.
- Run the Terminal commands above, then rescan.
- On an Intel Mac, make sure you downloaded v0.3.0 or
  later. Earlier releases only ran on Apple Silicon.

> "johnwave can't be opened" / "damaged" message

- This is the quarantine issue. Run the Terminal
  commands above.

Still stuck? Open an issue at:
https://github.com/johnclary/johnwave/issues

## Uninstall

Delete john* files from the folders above, then rescan plugins in your DAW.
