# Storage and cleanup

In **Settings**, select **Storage** between **Voice** and **How to use** on
Windows, or beside **Downloaded Tools** on Android. The **Storage & cleanup**
dialog opens at **Items to keep**. It checks sizes in the background when
you open it and updates them automatically after cleanup. The last measured
sizes stay visible while the next check runs. Use **Refresh sizes** to check
again after a download or work in Recorder. A partial scan is marked as
incomplete.

Storage and Tools show decimal file sizes (1 MB = 1,000,000 bytes).
The totals exclude the installed app and exports
saved outside app storage. Filesystem compression, hard links, open files and
pending work can make the space Windows or Android reports differ. A category
total is not an estimate of how much you can safely delete.

## Where to start

- **Recordings & project media** can grow by gigabytes in one session.
  To have Windows remove older projects with their original media, enable
  **Auto-delete older projects and original recordings**. The option is off by
  default. **Open Recorder** opens the installed recorder. Use **Projects**
  for direct deletion. **Open recordings folder** shows the files, which may
  still be in use by a project.
- **Tools and downloaded packs** grow when you add features. Use **Manage
  tools** to go directly to the list of downloads. Opening a feature again can
  download its dependencies. This category also counts interrupted downloads,
  recovery files and files left by older versions. Some cannot be verified
  and will stay. Removing pointer packs restores the saved original cursor
  settings first when a backup exists. When upgrading, Pointer Gallery can
  verify and reuse earlier downloads. Windows may still reference the old
  cursor files, so the app keeps those paths until you remove the packs.
- On Windows, **Remove all downloaded tools** stops active tools, downloads
  and installs. It keeps modified files in installed tools. It can delete
  edited files in recovery copies saved during repairs. Expand **Details**
  to see where a copy was saved and why. **Delete unchanged files** on a
  single copy keeps edited files.
- **Legacy offline models** have a separate removal action on Windows.
  Removing all downloaded tools skips standalone model folders. **Delete**
  on the legacy row deletes those entire folders, including files you added.
  Move personal files out first.
- **Browser data** includes both reusable downloads and persistent site data.
  When SGT starts, it checks the browser caches used by its tools. If a
  cache exceeds 64 MiB (about 67.1 MB), it clears the next time a tool opens that browser
  profile. **Clear browser cache** or **Clear caches** includes smaller
  caches too. Cookies, sign-ins and saved site data stay in place. The
  startup check limits how many files it inspects, so large or inaccessible folders
  can exceed the target.
- **Library, audio & transcripts** grow as you use the tools. Audio and
  images can be much larger than text. Lower the relevant limit below or
  remove individual entries. Save an export first if you need a permanent copy.
- **Other app data** includes preferences and files outside the named groups.
  This category has no bulk delete action. Keep files whose purpose is unclear.

## How much to keep

Limits count entries. They do not assign a disk quota to the whole app.

| Collection | Initial setting | Range | What happens when it fills up |
| --- | ---: | ---: | --- |
| Result Library / Android History | 50 | 10–200 | Keeps the newest entries. Older items and their attachments can be deleted as soon as you save. On Windows, recent inputs have a separate list with the same limit. |
| 3D and SVG results | 50 per tool | 10–200 | Counts each tool separately. Their files also share a 4 GiB budget. Older results can be removed before the item limit if space runs low. |
| Transcript lines | 50 lines | 20–200 | Translation Gummy keeps each translation with its original. Session separators count toward the limit. |
| TTS Playground on Windows | 10 recent clips | 5–50 | Older recent clips leave the list. Only verified, unchanged cached audio is eligible for removal. |
| Recorder projects on Windows | 50 projects | 10–100 | The recorder keeps the newest projects. Older projects with media stay unless you enable automatic removal of recorded projects. |
| Recent recorder backgrounds on Windows | 12 uploads | 4–24 | The recorder checks older uploads when open or at its next start. Backgrounds still used by projects stay. |

Set every limit in **Settings → Storage**. Drag the slider to preview the
count. Release it to save the final value and start cleanup. Cancelling a
drag leaves the saved limit in place. Lowering a limit can immediately
remove older entries, including
those hidden by a search. Save an export first if you need a permanent copy.
**Clear All** and **Delete all** act immediately and cover the entire list,
even during a search. The search field's × only clears the search.

- Clearing the Result Library also clears recalled inputs on Windows.
  It leaves creation results alone.
- **Delete all SVG files** removes verified result files, including those
  in Downloads or a folder you selected. Automatic cleanup leaves these
  user-owned files alone.
- In Image to 3D, **Delete all projects** removes saved projects for that
  tool. Copies you exported separately stay in place.
- In Recorder, **Delete all projects and recordings** also removes original
  recordings managed by the app. The automatic cleanup option only affects
  automatic removal.

The creation tools check the selection before deleting files. A changed
file or a shared result can stop the operation. Older entries without proof
of ownership can leave history while their files stay on disk. If storage
becomes unavailable during deletion, check the refreshed list before retrying.

Upgrading from a version with a single history limit carries that setting
forward when a separate creation limit has never been saved. Windows keeps
recorded projects by default, even above the limit. If you include them in
automatic cleanup, the recorder applies the saved setting when open or at
its next start. It skips the current project and keeps shared media.
Deleting projects can remove their original video and audio.

Active work, shared media, changed files and pending saves can delay cleanup.
A smaller count can take effect without immediately freeing all the bytes.
Original inputs in your own folders and exported copies stay there.

## Automatic maintenance

Windows shows **Clear recorder cache**, **Clear browser cache** or
**Clear caches**, depending on which files can still be cleared. The
recorder clears temporary audio and cursor previews immediately. The estimate
is a maximum. Files in use or files the app cannot verify stay in place.
Browser caches clear when you reopen the relevant tools. On Android you can
check sizes, change limits and manage downloads.

| Data | Automatic policy |
| --- | --- |
| Recorder waveforms | Up to 512 managed files and 64 MiB. |
| Recorder cursor frames | Up to 64 managed files and 256 MiB. |
| Windows browser cache | Each profile has a 32 MiB disk cache hint. At startup, SGT queues caches over 64 MiB for cleanup. Session-only pages and fonts no longer leave a new disk copy every time the app starts. |
| Pointer Gallery | Discards a verified archive after complete extraction. A retry can reuse an intact download and keeps edited originals. Refreshing a pack retires stale rendered previews. |
| Downloaded interfaces and help | Verified interface versions can retain one healthy rollback copy. The help index uses a single compressed cache entry. |
| Windows diagnostics | The session log compacts from 16 MiB toward 12 MiB. Up to eight completed incident reports and eight routine sessions share a 128 MiB budget. Incidents take priority. Active sessions stay. |
| Windows scratch files | Eligible media leftovers expire after seven days. Unchanged temporary control pictures expire after one day. Recovery works in batches. |
| Android clipboard images | Managed copies have a 64-file, 128 MiB budget. The newest eight are protected. |

These are maintenance targets for files the app can identify. Older versions
can leave files without enough information for safe removal. Interrupted
downloads may also stay so the next attempt can resume. Resetting the app
deletes much more than clearing caches. Keep that option for when you intend
to reset your settings and app data.

## Locations

On Windows, live data is in `%LOCALAPPDATA%\screen-goated-toolbox`.
Short-lived work goes under `%TEMP%\screen-goated-toolbox` and is outside
the live-data total. The Android view counts app-private data and the
app-specific history and diagnostic folders it uses on external storage.

Developer builds, verification runs and checkpoints live separately. See
[development storage](DEVELOPMENT.md#development-storage) for their policy.
