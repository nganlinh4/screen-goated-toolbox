# Optional Component Delivery

SGT ships a thin signed host. Optional interfaces, native runtimes, workers,
models, and external tools are installed only when a user opens or selects the
capability that needs them. Downloaded Tools is the product surface for repair,
status, and removal.

## Delivery source

Use an immutable upstream release or content-addressed model revision when one
exists. If an artifact has no suitable durable host, publish it as a uniquely
versioned asset on the
[`sgt-runtime-bundles`](https://github.com/nganlinh4/screen-goated-toolbox/releases/tag/sgt-runtime-bundles)
release. That release is append-only: never replace or delete an asset that a
released host can reference.
Signed component discovery enumerates the stable release's paginated asset API,
bounded per response. One discovery round is bounded in elapsed time across
enumeration and downloads, and in how many candidate catalogs it downloads.
Once a catalog is active, only strictly newer sequences are candidates. A
candidate whose download fails is skipped for that round; an immutable
candidate that cannot activate on this host (digest, signature, or host range)
is not downloaded again in the same session. Unrelated historical packages do
not consume a fixed catalog-entry allowance. Catalog size, digest, signature,
and host-compatibility checks still apply before activation.

Mutable branches, nightly aliases, floating model revisions, and guessed URLs
are not executable delivery contracts. HTTPS provides transport; the signed
host's exact size and SHA-256 record provides artifact identity.

## Development, staging, and production channels

Component work has three storage layers with different trust and retention
rules:

1. The managed local cache under `%LOCALAPPDATA%/SGT-Development/cache` holds
   two Cargo lanes, package jobs, staging contracts, and test evidence. It is
   bounded and disposable; it is never an application delivery source.
2. The mutable `sgt-runtime-staging` prerelease holds only current development
   candidates. A candidate keeps a content-addressed filename, is read back and
   hashed after upload, and may replace the previous candidate for the same
   contract. Only an explicitly opted-in debug build may use this tag.
3. The immutable `sgt-runtime-bundles` release holds promoted production bytes.
   Promotion copies the exact verified staging bytes, reads them back, writes a
   production URL into the reviewed contract, and never overwrites or deletes a
   published asset.

Do not create a release asset for every edit. Rebuild locally as often as
needed, replace the staging candidate when device or first-use testing needs a
remote object, and promote once when the component is ready for an app release.
Uploading or replacing the current `sgt-runtime-staging` candidate, verifying
its read-back, and selecting its isolated debug contract are ordinary authorized
development steps; no separate user approval is required. This authorization
also includes promoting tested component artifacts to append-only
`sgt-runtime-bundles`, verifying their read-back, and updating tracked delivery
contracts without separate approval. Hosting these component assets on a GitHub
release is included. Only publishing, promoting, or uploading a new production
SGT application version requires explicit user authorization. Component delivery
is not an application release. Uploading private/customer data is not authorized.
A published host references production only, so users on an existing app
version do not redownload while development candidates change.

The staging index and contracts contain no local paths. A debug staging build
uses an isolated component registry and disables production catalog discovery;
unchanged contracts fall back to their tracked production records. A release
build fails immediately if staging selection is present.

## Source-change rule

Any code or frontend change that changes an optional component's packaged bytes
invalidates that component's current delivery checkpoint. Rebuild only the
affected deterministic package. If its digest changed, upload a new asset whose
name contains the component version and digest prefix, read the published bytes
back, and update the tracked delivery contract before releasing the host. If the
digest did not change, reuse the existing asset and do not upload a duplicate.

The release tag is an artifact store, not a mutable update channel. Never replace
an existing asset under the same name and never delete an asset while any signed
host may reference it. Development may prepare packages locally, but debug and
release application code must exercise the same external verified contract; it
must not discover or fall back to a developer build directory.

Use `scripts/build-component-candidate.ps1` for standard Windows components,
shared UI assets and Android web packs. Use
`scripts/component_release.py` for staging, verification, and promotion. Local
package output belongs in the managed cache, not `local-runtime-bundles/` or a
new repository target directory. Package scripts accept an explicit output
directory; worker builds share the package Cargo lane. Package builders bring
each frontend to its lockfile through `scripts/build-frontend-dependencies.ps1`
(`npm ci`, skipped only while `node_modules` carries the stamp of the current
`package.json` and `package-lock.json`).

The `fonts`, `result-assets` and `android-web-assets` components use
`scripts/package_ui_assets.py`. Both hosts pin their UI contracts at build time.
`scripts/verify_update_catalog_sources.py` verifies all four public UI archives
and the Android music engine alongside the catalog assets. To compare local inputs against the tracked
contracts, run `py -3 scripts/package_ui_assets.py --require-delivery`.
Use the same staging and promotion flow for changed UI packs and advance the
source sequence when updating the tracked contracts.

Two packs belong to Be a DJ in the Android `full` app, which pins both at build time
(`mobile/androidApp/gradle/dj-delivery.gradle.kts`):

- its page is the `prompt-dj-web` archive of Windows, so a page for one host is a page for both;
- its engine is `android-live-music-v1.json` (`scripts/package_live_music_phone.py`). The app
  fetches single files out of this archive by their place in it, so they must stay stored
  without compression and the libraries must stay in front.

## Package boundaries

- Keep every user-visible capability independently installable and removable.
- Present one user-visible product as one Downloaded Tools lifecycle even when
  its verified delivery currently uses multiple internal artifacts. First use
  may prepare those artifacts concurrently, but status, repair, and removal
  belong to the product and Clean All counts it once.
- Windows Creation is physically delivered as one `creation-windows` archive,
  inventory, receipt, and removal unit. Its interface and native engine are
  partitions of that product archive, not independently selectable components.
- Share a dependency through an explicit reference, not by copying it into each
  feature package.
- Do not combine optional capabilities into a single convenience bundle.
- Keep user-created recordings, exports, history, settings, and source files
  outside component-owned directories.
- A host built without verified delivery metadata fails closed at first use and
  keeps core startup operational.

## Installation contract

Registry receipts support at most 100,000 files and 32 MiB of serialized JSON.
Writing, status reads and locked removal reads enforce the same bounds. A write
that exceeds the byte bound fails before creating a version root or replacing
its existing receipt. These limits do not grant execution authority: receipt
contents must still match the host-selected exact delivery inventory.

Each delivery record declares a component identifier, version, architecture,
host compatibility, dependency identifiers, exact archive size and SHA-256,
and an exact inventory of installed files.

The installer must:

1. deduplicate concurrent requests for the same component;
2. download to a bounded staging location;
3. verify archive size, digest, format, entry count, paths, and expanded size;
4. reject traversal, absolute paths, reparse points, links, and undeclared files;
5. write an ownership receipt for the verified inventory;
6. atomically publish an absent version directory; and
7. retain the previous usable version until the new version is verified.

Download progress is scoped to the install operation and component identity.
Concurrent installs remain visible until their own operations finish; a late
update from a retired operation cannot change a replacement. The recorder
worker reports bounded, coalesced progress snapshots over a separate loopback
datagram channel using a separate session-scoped token and monotonic sequence.
Snapshots carry each active operation's identity and measurement revision and
are periodically repeated so packet loss can heal; stale or malformed packets
are ignored. The host retires that session's progress when the worker
disconnects or is replaced. Progress reporting must not block an installer or
the worker's command channel; loss of progress reporting never changes
installation, cancellation, verification, or cleanup outcomes.

Executable workers additionally require architecture and protocol compatibility
checks before launch. A signed catalog or host update may select a newer version;
downloaded code never selects its own update source.

## Update and launch policy

The signed component catalog is bounded by minimum and maximum host versions.
It may select only immutable contracts with the same content-addressed URL,
archive digest, expanded inventory, and protocol checks required at build time.
Catalog discovery never turns HTTPS, a release filename, or a self-reported
version into trust.

- Mini-app UI packs check the app-selected compatible contract before open. A
  missing or newer pack downloads in the background, verifies, installs, and
  then opens without requiring a second click.
- Recorder and other workers update at their next open/session boundary, retain
  their component leases and file handles for the full process lifetime, and
  keep user-created output outside the component root.
- Creation is not a delivery exception. Its Windows executable and Android
  runtime artifacts are content-addressed, fully hashed, and explicitly tied to
  the main app version. A job repairs the app-selected version first; before job
  acceptance, a typed start failure may select one newer signed contract that is
  compatible with that same host and retry once. The creation backend is built
  in a separate repository; this repository owns only its delivery steps
  (download-and-verify, the tracked contracts, and the staging, packaging and
  publish scripts that the backend repository runs).
- Windows yt-dlp and Deno may select a newer signed contract after a typed tool
  failure and retry the operation once.
- Android Full discovers yt-dlp releases directly from its official upstream
  stable feed. The signed APK defines the upstream verification key. A candidate
  must match its exact tagged release and signed SHA-256 before a local
  compatibility probe and atomic activation. SGT still verifies the downloader's
  Android native runtimes through their existing delivery contracts.
- FFmpeg checks for an app-approved signed update while idle, no more than the
  catalog interval, and keeps the current verified version if no update exists.
- Native dependencies and models advance only through an app-approved catalog
  contract. They do not update themselves merely because a consumer failed.

If update discovery is offline or unavailable, an already selected verified
contract remains authoritative. A newly selected package is never published
into its version directory until its archive and complete installed inventory
pass verification. After a verified publish, superseded version directories are
pruned in the background: the published version and the most recently
published previous one (by receipt write time) stay as the rollback target.
Pruning waits while the component is leased, in use, being installed, or
pending removal (which then removes every version itself). It never touches a
version whose receipt cannot be read or names another component or version,
and it deletes through the same receipt-verified path as removal, so modified
and unrecorded files stay with their receipt. The prune is recorded before it
starts and cleared only when it finishes, so a crash or exit resumes it at the
next start; a transient failure retries later. Versions that updates kept
before pruning existed are found at startup: a component with more than two
version directories and no recorded prune gets one recorded against its newest
verifiable version, and the same rules apply. One removal pass deletes a
bounded number of version directories and reports the rest as kept files; the
next request continues with them.

External process tools follow the same rule. Windows owns `yt-dlp-x64`,
`ffmpeg-x64`, and `deno-x64` separately, holds every executable and notice file
open with read-only sharing for the complete child-process lifetime, and never
exposes a self-update or “latest” operation. Legacy shared-bin bytes are adopted
only when their complete size and SHA-256 inventory matches the signed host.
Downloaded workers never discover these tools through `PATH`, a system install,
or a developer directory. Before spawning a worker, the signed mother SGT host
resolves every declared tool capability from its component registry, installs
and verifies any missing contract on demand, passes the canonical managed path
explicitly, and retains the component lease and locked inventory for the whole
worker session. A typed missing-capability response may trigger the same
host-owned resolver and one retry; it must never tell the worker to install or
locate the tool itself.
WebView2 is different: SGT verifies and runs an exact Microsoft-signed bootstrapper,
while the installed Evergreen Runtime remains shared, system-managed software.

## Use and removal contract

Every active runtime, worker, model session, and feature install holds a lease.
Removal rejects new leases, cancels or drains installation, and becomes pending
until active leases end. A native library that cannot unload remains pending
until process restart.

A pending removal always ends in a state the user can act on: removed, required
by named installed components, or files kept at a reported path. A request that
installed dependents block is answered immediately and never becomes pending;
a persisted pending removal waits behind dependents only while each of them is
itself pending removal. Only transient I/O failures (a file another process
holds open or locked, a folder still listing an entry whose deletion is
pending) keep a removal pending: the waiting request retries its bounded pass
until its wait ends, and the background keeps retrying with backoff. A
permanent failure, such as access denied, a read-only or unsafe entry, or an
unreadable or mismatched receipt, cannot change by itself, so it ends the
removal with the affected version or component folder preserved and reported
as not fully removed. A version folder whose receipt is already gone is
deleted only when empty.

Removal first stops or cancels the owning feature and waits for its processes
and leases to finish. It then deletes regular, non-reparse files listed in a
valid ownership receipt only when their size and digest still match. Missing
files are harmless; modified, unrecorded, and unsafe entries are preserved and
reported. Clean All applies this same owner-shutdown and receipt-bounded removal
contract to every installed component; it must not delete broad application-data
roots or rely on a hard-coded component list. Its only broader deletion is the
quarantined recovery copy described below.

Recorder worker shutdown protocol 2 requires the host to own a separate contained
job for native helpers. Helpers attach before execution; the worker's WebView2
children retain their required breakaway policy. Removal terminates and verifies
both worker and helper jobs before releasing component leases. Export cancellation
stops the helper tree, and pending cleanup continues to hold export admission and
component ownership. A host and recorder worker must agree on this protocol
before the session opens.

Repair atomically moves an invalid managed version into a visible recovery
directory and records its exact inventory. Downloaded Tools reports the reason
and recovery path. Each record carries an HMAC tag keyed by a random
per-installation secret in local app data, sealed with DPAPI for the current
Windows user, so cleanup authority survives restarts; a record that is edited,
untagged, or from another profile is listed with its files preserved. A bare
key written by an earlier build is sealed and atomically replaced on first use.
A key that cannot be unsealed is never trusted and is replaced, so records it
tagged stay unverified with their files preserved; a key file that cannot be
opened leaves every record unverified until it can. Routine recovery cleanup
removes only record-declared regular files whose size and digest still match. A
recovery directory is an already-invalid copy, not an installed component, so
an explicit, confirmed Clean All also removes its changed record-declared
regular files; reparse and unknown bytes remain visible and preserved.
Installed components never take this exception.

Shared dependencies are removed only when no installed component or active
lease references them. Interrupted installs, pending removals, and recorded
prunes are reconciled on startup without triggering a download.

Each registry mutation releases the cross-process mutation guard before
resuming unrelated pending removals. Waiting for one component's active lease
must not monopolize the registry or make another component report that the
registry is busy.

Downloaded Tools status is live state, not dialog-open state. Completion of a
background install, repair, or removal must invalidate the affected presence
and size caches and wake the UI. Acceptance must observe the correct status and
installed size without closing or reopening the dialog.

## Release gate

Before building a release host:

1. produce deterministic component archives and delivery manifests;
2. confirm every asset name is new on its selected release;
3. upload without overwrite flags;
4. download the published asset again and verify size and SHA-256;
5. build every platform/flavor from the same reviewed delivery catalog; and
6. test first use, offline failure, cancellation, repair, concurrent use,
   active-use removal, restart completion, and Clean All preservation.

Staging development candidates, promoting production component artifacts, and
publishing an application release are separate checkpoints. Authorized
development includes staging, verified production component promotion, and
tracked delivery-contract updates as described above, without separate approval.
Publishing, promoting, or uploading a new production SGT application version
requires explicit user authorization.
