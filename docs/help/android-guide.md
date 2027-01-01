# Android guide

## App surfaces and permissions

The Android companion uses native screens and optional overlays. Overlay-based results require the system permission to display over other apps. When that permission is missing, the app keeps the pending Help Assistant question, opens the Android permission page, and retries after permission is granted.

Microphone, notifications, media projection, accessibility, and nearby-device permissions are requested only by features that need them. Denying a permission keeps the affected capability unavailable and does not grant a substitute authority.

## Live workflows

Android supports live capture, transcription, translation, and text-to-speech. A foreground service or overlay may remain active while the main activity is not visible. Use the feature's Stop action to finish the active job.

## Phone Control

Phone Control uses the same stable product contract in Full and Play distributions. Available actions depend on granted Android capabilities. Accessibility provides ordinary UI interaction. Additional explicitly configured authority may provide bounded device operations that Accessibility cannot perform. Missing authority is reported instead of pretending the action succeeded.

## Be a DJ

Be a DJ makes endless music on your phone, without an account or internet connection. The first Play checks whether your phone is fast enough and then downloads the music engine (about 500 MB). Tap a bottle to drop a style into the water, or pull it up out of the shelf and drop it where you want it. Drag an ink back to the shelf, or tap its ×, to take it out. Hold a bottle to clear the shelf: tap every style you no longer want there, then the check mark. Write a style again to bring it back. Pull the edge of an ink, or pinch it, to hear more or less of it. Double-tap an ink to write any other style, mood or instrument. You can switch the drums off and record without loss; recordings go to Downloads. The music plays on when you switch apps, and the notification has play, pause and stop. Be a DJ needs the version of the app from GitHub and a fast phone with 6 GB of memory or more. A phone that is too slow is told so before the big download. To free the space again, delete the music engine under Downloaded Tools.

## Creation projects

Image to 3D and Image to SVG share the project-style Creation flow. Jobs may continue in the background. Completed artifacts are subject to history limits and a shared storage budget. Download results you want to keep to Android's user-visible storage.

## Full and Play distributions

Full and Play provide the same user-facing capability where a feature is released. They may obtain large native components differently: Full can download verified runtime archives, while Play can use on-demand delivery. Packaging differences do not create a separate workflow. Two tools need code that Play does not allow to be downloaded, so only Full has them: Video Downloader and Be a DJ.

## Downloaded Tools and cleanup

In Settings, tap Storage beside Downloaded Tools. Storage & cleanup shows how much space your app data uses. Tap Manage tools to go directly to your downloads. Tap Refresh sizes to check again after a change.

Under Items to keep, choose how many History items, 3D and SVG results, and transcript lines to save. The limit for 3D and SVG applies to each tool separately. Release a slider to save. Lowering a limit can immediately delete older items and attachments. Translation Gummy keeps translations with their originals. Your exports stay in place. See [Storage and cleanup](../STORAGE.md) for defaults and exceptions.

Clear All acts immediately, even during a search. Delete all SVG files removes the linked results, including files in Downloads. In Image to 3D, Delete all projects leaves exported copies alone.

Downloaded Tools lists tools and models on your device. Removing a tool stops any work that uses it. Your results and saved projects stay in place.

## Troubleshooting

If an overlay does not appear, confirm the display-over-other-apps permission. If a capture session cannot start, confirm microphone or media-projection permission as appropriate. If a managed runtime is unavailable, open Downloaded Tools and retry or repair it while online.
