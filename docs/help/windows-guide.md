# Windows guide

## Main window and preset graph

The Windows app is a portable executable. The main window provides the visual preset graph, settings, history, and launchers for focused tools. Presets can be launched from the main window, preset wheel, favorite bubble, or configured shortcuts. Drag a preset by its icon to change its place in the column. An update puts a new preset next to related ones and leaves your order alone. To get the original order back, open Restore defaults in Settings, choose Deselect all and tick Order only next to Presets & profiles.

## Capture and overlays

Windows supports screen, window, region, microphone, system-audio, and supported per-app capture workflows. Result overlays can stream text, render Markdown, remain above other windows, and expose copy or save actions appropriate to the result.

The Extract text (offline) preset reads a captured picture on your PC without an internet connection or a key. The first use downloads the reader, which Screen Translate also uses, and shows the progress. It copies the text like Extract text does. It reads English, Vietnamese, Korean, Chinese, Japanese and several other scripts.

## Computer Control

Computer Control uses your Gemini API key and can see and operate the desktop. In any mode, click the orb, type a command and press Enter. Press Escape to dismiss the input box.

- **Start voice** enables speech and microphone input. The orb has separate speaker and microphone switches. Muting the microphone leaves the capture device open.
- **Start text-only** sends typed commands directly to the planner with all tools available.
- **GUI test** sends typed commands to the same planner with only GUI actions and observation available. It disables generated programs and direct launches.

Both text modes leave the microphone closed and spoken replies off. The orb keeps the latest command number, status and short result visible. Wait for the result before typing another command. A new command stops unfinished work.

Move the mouse, press Escape during work or choose **Stop task** (square) to interrupt a task. Choose **End session** (×) on the orb or **Stop** in the Computer Control dialog to close it. The configured hotkey ends an active session and starts voice mode when inactive.

## Screen Record

Screen Record captures a display, window, or region and opens a project editor. The editor supports trimming, zoom and camera motion, cursor rendering, backgrounds, subtitles, narration, and export. Preview and export use the same composition parameters. Exported videos are written only when the user chooses an export action.

## Mini apps

Be a DJ makes endless music on your PC, without an account or internet connection. The first Play downloads the music engine (about 500 MB). Click a bottle to drop a style into the water, or drag it to where you want it. Drag an ink back to the shelf, or click its ×, to take it out. Right-click a bottle to clear the shelf: click every style you no longer want there, then the check mark. Write a style again to bring it back. Pull the edge of an ink to hear more or less of it. Double-click an ink to write any other style, mood or instrument. You can switch the drums off, record without loss, save a picture of the water and turn knobs on a MIDI controller. A PC that is too slow says so and the music pauses now and then. Translation Gummy provides continuous translation with its own compact controls. TTS Playground provides voice experimentation and export. Image to SVG and Image to 3D use the shared Creation project history and explicit download behavior.

## Storage and cleanup

In Settings, select Storage between Voice and How to use. Storage & cleanup shows what takes up the most space in the app folder. Exports saved elsewhere are excluded. You can clear the recorder cache, the browser cache or both. The recorder frees space immediately. Browser caches clear when you reopen the tools that use them. Your recordings, projects, tools and sign-ins stay in place.

Under Items to keep, release a slider to save. Lowering a limit can immediately delete older items and attachments. The Result Library limit applies separately to saved results and recent inputs. The 3D and SVG tools each keep the number of results you choose. Translation Gummy keeps translations with their originals. The other limits cover recent speech clips, custom backgrounds and recorder projects.

Clear All acts immediately, even during a search. In Image to SVG, Delete all SVG files deletes the linked results, including files in Downloads. In Image to 3D, Delete all projects leaves exported copies alone.

Projects with recordings stay by default, even above the limit. To delete older projects and their original recordings automatically, turn on Auto-delete older projects and original recordings. Recorder applies the limit while open or the next time it starts. It keeps the current project, shared files and exports. To delete one project, open Recorder → Projects.

Select Manage tools to see your downloads. Remove all downloaded tools stops active tools, downloads and installs. It keeps recordings, exports, results, history and settings. Edited files in installed tools stay, but edited recovery copies may be deleted. Under Legacy offline models, Delete removes entire standalone model folders, including files you added. See [Storage and cleanup](../STORAGE.md) for defaults and exceptions.

## Troubleshooting

Web-based mini apps require the Microsoft Edge WebView2 Runtime. If a downloadable feature fails to open, use Downloaded Tools to inspect or repair its component. If capture fails, verify the requested Windows privacy permission and that the target still exists. If an existing verified component is available while offline, the app continues using it.
