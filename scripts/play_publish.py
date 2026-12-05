"""Upload an Android App Bundle to Google Play and roll it out to a track.

Uses the Google Play Developer API (androidpublisher v3) — no Gradle/AGP
coupling. Takes an already-built .aab (e.g. from mobile/build-release.ps1).

Setup (one-time):
  1. Play Console -> Setup -> API access -> create a service account
     (links to Google Cloud), download its JSON key.
  2. In API access, grant that service account release permission for this app.
  3. Keep the JSON key outside the repo and set PLAY_SERVICE_ACCOUNT_JSON in
     the ignored root .env. The process environment and --credentials override it.

Install deps:
  pip install google-api-python-client google-auth

Examples:
  # Full production rollout with release notes:
  python scripts/play_publish.py --aab mobile/.../androidApp-play-release.aab \
      --track production --notes-file play-notes-5.3.0.txt

  # Staged 20% rollout:
  python scripts/play_publish.py --aab <bundle> --track production --fraction 0.2

  # Internal track (no review wait), to smoke-test the pipeline:
  python scripts/play_publish.py --aab <bundle> --track internal
"""

import argparse
import os
from pathlib import Path
import sys

if __package__:
    from .catalog_model_discovery import read_dotenv
else:
    from catalog_model_discovery import read_dotenv

ROOT = Path(__file__).resolve().parents[1]
PACKAGE_NAME = "dev.screengoated.toolbox.mobile"
SCOPES = ["https://www.googleapis.com/auth/androidpublisher"]
PLAY_NOTE_LIMIT = 500  # Google Play caps release notes at 500 chars per language.


def configured_play_credentials() -> Path | None:
    name = "PLAY_SERVICE_ACCOUNT_JSON"
    path = os.environ.get(name) or read_dotenv(ROOT / ".env").get(name)
    return Path(path).expanduser() if path else None


def main() -> int:
    parser = argparse.ArgumentParser(description="Publish an AAB to Google Play.")
    parser.add_argument("--aab", help="Path to the .aab to upload (omit if --version-code given).")
    parser.add_argument("--version-code", type=int,
                        help="Use an already-uploaded versionCode instead of uploading a new .aab.")
    parser.add_argument("--track", default="production",
                        help="Track: production | beta | alpha | internal (default: production).")
    parser.add_argument("--notes-md",
                        help="Single release-notes file (tmp-release-notes-<VERSION>.md). "
                             "Every '## play <locale>' section is published.")
    parser.add_argument("--notes-file", action="append", default=[],
                        help="Release-notes text file (<=500 chars for Play). "
                             "Repeat with --lang for several locales. Prefer --notes-md.")
    parser.add_argument("--lang", action="append", default=[],
                        help="Release-notes language for the matching --notes-file "
                             "(default: en-US). Repeat once per --notes-file.")
    parser.add_argument("--fraction", type=float, default=1.0,
                        help="Rollout fraction 0<f<=1 (1.0 = full, default).")
    parser.add_argument("--credentials", type=Path,
                        help="Override PLAY_SERVICE_ACCOUNT_JSON from the environment or root .env.")
    args = parser.parse_args()

    try:
        credentials = args.credentials.expanduser() if args.credentials is not None else configured_play_credentials()
        credentials_ready = credentials is not None and credentials.is_file()
    except (OSError, RuntimeError, ValueError):
        return _fail("Cannot read the Play credential configuration.")
    if not credentials_ready:
        return _fail("Service-account JSON not found. Set PLAY_SERVICE_ACCOUNT_JSON or pass --credentials.")
    if not args.version_code and not (args.aab and os.path.exists(args.aab)):
        return _fail("Provide --aab <path> or --version-code <int>.")
    if not (0.0 < args.fraction <= 1.0):
        return _fail("--fraction must be between 0 (exclusive) and 1.0.")

    try:
        from google.oauth2 import service_account
        from googleapiclient.discovery import build
        from googleapiclient.http import MediaFileUpload
    except ImportError:
        return _fail("Missing deps. Run: pip install google-api-python-client google-auth")

    creds = service_account.Credentials.from_service_account_file(credentials, scopes=SCOPES)
    service = build("androidpublisher", "v3", credentials=creds, cache_discovery=False)
    edits = service.edits()

    edit_id = edits.insert(packageName=PACKAGE_NAME, body={}).execute()["id"]

    if args.version_code:
        version_code = args.version_code
        print(f"  using existing versionCode {version_code} (skipping upload)")
    else:
        print(f"Uploading {os.path.basename(args.aab)} ...")
        media = MediaFileUpload(args.aab, mimetype="application/octet-stream", resumable=True)
        bundle = edits.bundles().upload(
            packageName=PACKAGE_NAME, editId=edit_id, media_body=media,
        ).execute()
        version_code = bundle["versionCode"]
        print(f"  uploaded versionCode {version_code}")

    release = {
        "versionCodes": [str(version_code)],
        "status": "completed" if args.fraction >= 1.0 else "inProgress",
    }
    if args.fraction < 1.0:
        release["userFraction"] = args.fraction
        # countryTargeting is only valid on staged (in-progress) releases.
        release["countryTargeting"] = {"includeRestOfWorld": True}
    if args.notes_md:
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        from release_notes import play_locales
        found = play_locales(args.notes_md)
        if not found:
            return _fail(f"No '## play <locale>' section in {args.notes_md}.")
        release_notes = []
        for lang, notes in found:
            if len(notes) > PLAY_NOTE_LIMIT:
                print(f"  WARNING: {lang} notes are {len(notes)} chars; "
                      f"Play caps at {PLAY_NOTE_LIMIT}. Truncating.")
                notes = notes[:PLAY_NOTE_LIMIT]
            release_notes.append({"language": lang, "text": notes})
            print(f"  notes {lang}: {len(notes)} chars")
        release["releaseNotes"] = release_notes
    elif args.notes_file:
        langs = args.lang or ["en-US"]
        if len(langs) != len(args.notes_file):
            return _fail(
                f"Got {len(args.notes_file)} --notes-file and {len(langs)} --lang. "
                "Pass one --lang per --notes-file so each locale keeps its own text."
            )
        release_notes = []
        for path, lang in zip(args.notes_file, langs):
            notes = open(path, encoding="utf-8").read().strip()
            if len(notes) > PLAY_NOTE_LIMIT:
                print(f"  WARNING: {lang} notes are {len(notes)} chars; "
                      f"Play caps at {PLAY_NOTE_LIMIT}. Truncating.")
                notes = notes[:PLAY_NOTE_LIMIT]
            release_notes.append({"language": lang, "text": notes})
            print(f"  notes {lang}: {len(notes)} chars from {os.path.basename(path)}")
        release["releaseNotes"] = release_notes

    edits.tracks().update(
        packageName=PACKAGE_NAME, editId=edit_id, track=args.track,
        body={"track": args.track, "releases": [release]},
    ).execute()

    # Some apps cannot have edits sent for review through the API. Play rejects the plain
    # commit and names the parameter it needs; retry that way and say plainly that the
    # release then has to be sent for review from the Console.
    sent_for_review = True
    try:
        edits.commit(packageName=PACKAGE_NAME, editId=edit_id).execute()
    except Exception as error:
        if "changesNotSentForReview" not in str(error):
            raise
        sent_for_review = False
        edits.commit(
            packageName=PACKAGE_NAME, editId=edit_id, changesNotSentForReview=True,
        ).execute()

    pct = f"{args.fraction * 100:.0f}%"
    print(f"Done: '{args.track}' release committed (versionCode {version_code}, rollout {pct}).")
    if sent_for_review:
        print("Google review follows for production.")
    else:
        print("NOT yet submitted: open Play Console and use 'Send for review' to start review.")
    return 0


def _fail(message: str) -> int:
    print(f"ERROR: {message}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
