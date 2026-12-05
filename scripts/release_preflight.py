"""Check release credential setup with status-only output and read-only GitHub calls."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess

if __package__:
    from .catalog_model_discovery import credential_pool, read_dotenv
    from .play_publish import configured_play_credentials
else:
    from catalog_model_discovery import credential_pool, read_dotenv
    from play_publish import configured_play_credentials


ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = "nganlinh4/screen-goated-toolbox"
SIGNING_SECRET = "SGT_UPDATE_CATALOG_P256_PRIVATE_KEY_PEM_BASE64"


def signing_passwords_configured() -> bool:
    path = Path.home() / ".gradle" / "gradle.properties"
    if path.is_file():
        properties = {}
        for line in path.read_text(encoding="utf-8-sig").splitlines():
            match = re.fullmatch(r"(sgt\.release\.(?:storePassword|keyPassword))=(.*)", line)
            if match:
                properties[match[1]] = match[2]
        if all(properties.get(f"sgt.release.{name}", "").strip() for name in ("storePassword", "keyPassword")):
            return True
    return all(os.environ.get(name, "").strip() for name in ("SGT_RELEASE_STORE_PASSWORD", "SGT_RELEASE_KEY_PASSWORD"))


def play_credentials_configured(path: Path | None) -> bool:
    if path is None:
        path = configured_play_credentials()
    if path is None:
        return False
    path = path.expanduser().resolve()
    if path.is_relative_to(ROOT) or not path.is_file():
        return False
    credential = json.loads(path.read_text(encoding="utf-8"))
    return (
        isinstance(credential, dict)
        and credential.get("type") == "service_account"
        and all(isinstance(credential.get(field), str) and credential[field].strip()
                for field in ("client_email", "private_key", "token_uri"))
    )


def github(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["gh", *args], cwd=ROOT, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL, encoding="utf-8", timeout=20, check=False,
    )


def github_status() -> tuple[str, str, str]:
    try:
        if github("auth", "status", "--active", "--hostname", "github.com").returncode != 0:
            return "missing or unavailable", "unverified", "unverified"
    except FileNotFoundError:
        return "missing", "unverified", "unverified"
    except (OSError, subprocess.TimeoutExpired):
        return "unverified", "unverified", "unverified"

    permission = "unverified"
    secret = "unverified"
    try:
        repo = github("repo", "view", REPOSITORY, "--json", "viewerPermission", "--jq", ".viewerPermission")
        if repo.returncode == 0:
            permission = "OK" if repo.stdout.strip() in {"ADMIN", "MAINTAIN", "WRITE"} else "missing"
        secrets = github("secret", "list", "--repo", REPOSITORY, "--app", "actions",
                         "--json", "name", "--jq", ".[].name")
        if secrets.returncode == 0:
            secret = "OK" if SIGNING_SECRET in secrets.stdout.splitlines() else "missing"
    except (OSError, ValueError, subprocess.TimeoutExpired):
        pass
    return "OK", permission, secret


def status(check, *args) -> str:
    try:
        return "OK" if check(*args) else "missing"
    except (OSError, ValueError, RuntimeError):
        return "invalid or unreadable"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--play-credentials", type=Path,
                        help="Override PLAY_SERVICE_ACCOUNT_JSON from the environment or root .env.")
    args = parser.parse_args()

    checks = {
        "Android release keystore": status((ROOT / "mobile" / "release.keystore").is_file),
        "Android signing passwords": status(signing_passwords_configured),
        "Play service-account JSON": status(play_credentials_configured, args.play_credentials),
        "Gemini embedding keys": status(lambda: credential_pool("GEMINI_API_KEY", read_dotenv(ROOT / ".env"))),
    }
    auth, permission, secret = github_status()
    checks.update({
        "GitHub CLI authentication": auth,
        "GitHub repository write access": permission,
    })
    required_checks_pass = all(result == "OK" for result in checks.values())
    checks["GitHub Actions signing secret"] = secret
    for name, result in checks.items():
        print(f"{name} - {result}")
    # A release operator may be able to publish without permission to list Actions secrets.
    return int(not required_checks_pass or secret == "missing")


if __name__ == "__main__":
    raise SystemExit(main())
