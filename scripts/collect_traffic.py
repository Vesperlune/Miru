#!/usr/bin/env python3
"""Collects GitHub repository traffic (clones, views, referrers) and release download metrics.

Persists an idempotent daily history on the `traffic-data` orphan branch so metrics outlive
GitHub's 14-day retention window, alongside Shields.io endpoint JSON badges and a Markdown report.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import os
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

API_BASE = "https://api.github.com"
API_VERSION = "2022-11-28"


def format_compact(n: int) -> str:
    """Format integer with comma separators cleanly for badges and tables."""
    return f"{n:,}"


def api_get_rest(endpoint: str, token: str) -> Any:
    url = f"{API_BASE}/{endpoint.lstrip('/')}"
    req = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token}",
            "X-GitHub-Api-Version": API_VERSION,
            "User-Agent": "miru-traffic-collector",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        body = err.read().decode("utf-8", errors="replace")
        if err.code in (401, 403):
            raise RuntimeError(
                f"GitHub API {err.code} on /{endpoint}: {body}. "
                "Ensure secrets.TRAFFIC_TOKEN is a fine-grained PAT with "
                "'Administration: Read-only' permission on this repository."
            ) from err
        raise RuntimeError(f"GitHub API {err.code} on /{endpoint}: {body}") from err


def api_get_gh(endpoint: str) -> Any:
    res = subprocess.run(
        ["gh", "api", endpoint.lstrip("/")],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if res.returncode != 0:
        raise RuntimeError(f"gh api /{endpoint} failed: {res.stderr.strip()}")
    return json.loads(res.stdout)


def iso_date_from_timestamp(ts: str) -> str:
    return ts[:10]


def merge_traffic_data(
    existing: dict[str, Any] | None,
    *,
    repo: str,
    repo_meta: dict[str, Any],
    clones_payload: dict[str, Any],
    views_payload: dict[str, Any],
    referrers_payload: list[dict[str, Any]],
    releases_payload: list[dict[str, Any]],
    today_utc: str | None = None,
    now_utc_iso: str | None = None,
) -> dict[str, Any]:
    """Idempotently merge 14-day rolling traffic payloads into a persistent date-keyed archive."""
    if today_utc is None:
        today_utc = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%d")
    if now_utc_iso is None:
        now_utc_iso = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    created_date = iso_date_from_timestamp(repo_meta.get("created_at") or today_utc)
    stars = int(repo_meta.get("stargazers_count") or 0)
    forks = int(repo_meta.get("forks_count") or 0)

    daily: dict[str, dict[str, int]] = {}
    if existing and isinstance(existing.get("daily"), dict):
        for date_str, rec in existing["daily"].items():
            daily[date_str] = {
                "clones": int(rec.get("clones", 0)),
                "unique_cloners": int(rec.get("unique_cloners", 0)),
                "views": int(rec.get("views", 0)),
                "unique_visitors": int(rec.get("unique_visitors", 0)),
                "release_downloads": int(rec.get("release_downloads", 0)),
                "stars": int(rec.get("stars", 0)),
                "forks": int(rec.get("forks", 0)),
            }

    def ensure_day(d: str) -> dict[str, int]:
        if d not in daily:
            daily[d] = {
                "clones": 0,
                "unique_cloners": 0,
                "views": 0,
                "unique_visitors": 0,
                "release_downloads": 0,
                "stars": 0,
                "forks": 0,
            }
        return daily[d]

    for row in clones_payload.get("clones", []):
        d = iso_date_from_timestamp(row["timestamp"])
        cnt = int(row.get("count", 0))
        uniq = int(row.get("uniques", 0))
        if d < created_date and cnt == 0 and uniq == 0:
            continue
        cur = ensure_day(d)
        cur["clones"] = max(cur["clones"], cnt)
        cur["unique_cloners"] = max(cur["unique_cloners"], uniq)

    for row in views_payload.get("views", []):
        d = iso_date_from_timestamp(row["timestamp"])
        cnt = int(row.get("count", 0))
        uniq = int(row.get("uniques", 0))
        if d < created_date and cnt == 0 and uniq == 0:
            continue
        cur = ensure_day(d)
        cur["views"] = max(cur["views"], cnt)
        cur["unique_visitors"] = max(cur["unique_visitors"], uniq)

    release_assets: list[dict[str, Any]] = []
    total_release_downloads = 0
    for rel in releases_payload:
        tag = rel.get("tag_name") or rel.get("name") or ""
        for asset in rel.get("assets", []):
            dl = int(asset.get("download_count", 0))
            total_release_downloads += dl
            release_assets.append(
                {
                    "tag": tag,
                    "name": str(asset.get("name", "")),
                    "downloads": dl,
                    "size_bytes": int(asset.get("size", 0)),
                }
            )

    today_rec = ensure_day(today_utc)
    today_rec["release_downloads"] = max(today_rec["release_downloads"], total_release_downloads)
    today_rec["stars"] = stars
    today_rec["forks"] = forks

    sorted_daily = {k: daily[k] for k in sorted(daily.keys())}
    dates = list(sorted_daily.keys())

    total_clones = sum(v["clones"] for v in sorted_daily.values())
    total_views = sum(v["views"] for v in sorted_daily.values())

    referrers_14d = [
        {
            "referrer": str(item.get("referrer", "")),
            "count": int(item.get("count", 0)),
            "uniques": int(item.get("uniques", 0)),
        }
        for item in referrers_payload
    ]

    return {
        "repo": repo,
        "created_date": created_date,
        "updated_at": now_utc_iso,
        "totals": {
            "clones": total_clones,
            "views": total_views,
            "release_downloads": total_release_downloads,
            "stars": stars,
            "forks": forks,
            "days_tracked": len(sorted_daily),
            "first_date": dates[0] if dates else created_date,
        },
        "daily": sorted_daily,
        "referrers_14d": referrers_14d,
        "release_assets": release_assets,
    }


def write_outputs(out_dir: Path, state: dict[str, Any]) -> None:
    data_dir = out_dir / "data"
    badges_dir = out_dir / "badges"
    data_dir.mkdir(parents=True, exist_ok=True)
    badges_dir.mkdir(parents=True, exist_ok=True)

    # 1. Canonical JSON archive
    (data_dir / "traffic.json").write_text(
        json.dumps(state, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )

    # 2. Chronological CSV export
    csv_path = data_dir / "history.csv"
    with csv_path.open("w", encoding="utf-8", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "date",
                "clones",
                "unique_cloners",
                "views",
                "unique_visitors",
                "release_downloads",
                "stars",
                "forks",
            ]
        )
        for date_str, rec in state["daily"].items():
            writer.writerow(
                [
                    date_str,
                    rec["clones"],
                    rec["unique_cloners"],
                    rec["views"],
                    rec["unique_visitors"],
                    rec["release_downloads"],
                    rec["stars"],
                    rec["forks"],
                ]
            )

    # 3. Shields.io Endpoint v1 JSON badges
    totals = state["totals"]
    badge_specs = {
        "clones.json": ("Clones", format_compact(totals["clones"]), "2563EB"),
        "views.json": ("Views", format_compact(totals["views"]), "0EA5E9"),
        "downloads.json": ("Downloads", format_compact(totals["release_downloads"]), "16A34A"),
    }
    for fname, (label, msg, color) in badge_specs.items():
        payload = {
            "schemaVersion": 1,
            "label": label,
            "message": msg,
            "color": color,
        }
        (badges_dir / fname).write_text(
            json.dumps(payload, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
            newline="\n",
        )

    # 4. Human-readable Markdown traffic report on the `traffic-data` branch root
    repo = state["repo"]
    lines = [
        f"# {repo} — Traffic & Download Archive",
        "",
        f"> Automated daily archive bypassing GitHub's 14-day traffic retention window. Last updated: `{state['updated_at']}`.",
        "",
        f"[← Back to Code (`main`)](https://github.com/{repo}) · [Raw JSON](./data/traffic.json) · [Raw CSV](./data/history.csv)",
        "",
        "## Summary",
        "",
        "| Metric | Value |",
        "| :--- | ---: |",
        f"| **Cumulative Clones** | **{format_compact(totals['clones'])}** |",
        f"| **Cumulative Views** | **{format_compact(totals['views'])}** |",
        f"| **Release Asset Downloads** | **{format_compact(totals['release_downloads'])}** |",
        f"| **Stars / Forks** | {format_compact(totals['stars'])} / {format_compact(totals['forks'])} |",
        f"| **Tracked Window** | `{totals['first_date']}` → `{state['updated_at'][:10]}` ({totals['days_tracked']} days) |",
        "",
    ]

    if state.get("release_assets"):
        lines.extend(
            [
                "## Release Asset Downloads",
                "",
                "| Tag | Asset | Downloads |",
                "| :--- | :--- | ---: |",
            ]
        )
        for asset in state["release_assets"]:
            lines.append(
                f"| `{asset['tag']}` | `{asset['name']}` | {format_compact(asset['downloads'])} |"
            )
        lines.append("")

    if state.get("referrers_14d"):
        lines.extend(
            [
                "## Top Referrers (Rolling 14 Days)",
                "",
                "| Referrer | Views | Unique Visitors |",
                "| :--- | ---: | ---: |",
            ]
        )
        for ref in state["referrers_14d"]:
            lines.append(
                f"| `{ref['referrer']}` | {format_compact(ref['count'])} | {format_compact(ref['uniques'])} |"
            )
        lines.append("")

    recent_days = list(reversed(list(state["daily"].items())))[:30]
    lines.extend(
        [
            "## Daily History (Latest 30 Days)",
            "",
            "> Note: Daily `Unique Cloners` and `Unique Visitors` are per-day distinct users reported by GitHub and should not be summed across multiple days; full history is stored in [data/history.csv](./data/history.csv).",
            "",
            "| Date (UTC) | Clones | Unique Cloners | Views | Unique Visitors | Downloads | Stars |",
            "| :--- | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
    )
    for d_str, rec in recent_days:
        lines.append(
            f"| `{d_str}` | {rec['clones']} | {rec['unique_cloners']} | "
            f"{rec['views']} | {rec['unique_visitors']} | "
            f"{rec['release_downloads']} | {rec['stars']} |"
        )
    lines.append("")

    (out_dir / "README.md").write_text("\n".join(lines), encoding="utf-8", newline="\n")


class TrafficCollectorTests(unittest.TestCase):
    def test_idempotent_merge_and_pre_creation_filter(self) -> None:
        meta = {"created_at": "2026-12-08T14:10:00Z", "stargazers_count": 5, "forks_count": 1}
        clones_day1 = {
            "clones": [
                {"timestamp": "2026-12-07T00:00:00Z", "count": 0, "uniques": 0},
                {"timestamp": "2026-12-08T00:00:00Z", "count": 41, "uniques": 21},
            ]
        }
        views_day1 = {
            "views": [
                {"timestamp": "2026-12-07T00:00:00Z", "count": 0, "uniques": 0},
                {"timestamp": "2026-12-08T00:00:00Z", "count": 29, "uniques": 1},
            ]
        }
        releases = [
            {"tag_name": "v0.1.0", "assets": [{"name": "setup.exe", "download_count": 3, "size": 100}]}
        ]

        s1 = merge_traffic_data(
            None,
            repo="Vesperlune/Miru",
            repo_meta=meta,
            clones_payload=clones_day1,
            views_payload=views_day1,
            referrers_payload=[{"referrer": "github.com", "count": 10, "uniques": 2}],
            releases_payload=releases,
            today_utc="2026-12-09",
            now_utc_iso="2026-12-09T00:15:00Z",
        )
        self.assertNotIn("2026-12-07", s1["daily"])
        self.assertEqual(s1["totals"]["clones"], 41)
        self.assertEqual(s1["totals"]["views"], 29)
        self.assertEqual(s1["totals"]["release_downloads"], 3)

        # Day 2 overlapping window must not double-count Dec 8 and retains monotonic max
        clones_day2 = {
            "clones": [
                {"timestamp": "2026-12-08T00:00:00Z", "count": 45, "uniques": 23},
                {"timestamp": "2026-12-09T00:00:00Z", "count": 12, "uniques": 7},
            ]
        }
        views_day2 = {
            "views": [
                {"timestamp": "2026-12-08T00:00:00Z", "count": 20, "uniques": 1},
                {"timestamp": "2026-12-09T00:00:00Z", "count": 18, "uniques": 6},
            ]
        }
        s2 = merge_traffic_data(
            s1,
            repo="Vesperlune/Miru",
            repo_meta={"created_at": "2026-12-08T14:10:00Z", "stargazers_count": 8, "forks_count": 2},
            clones_payload=clones_day2,
            views_payload=views_day2,
            referrers_payload=[],
            releases_payload=releases,
            today_utc="2026-12-09",
            now_utc_iso="2026-12-09T12:00:00Z",
        )
        self.assertEqual(s2["daily"]["2026-12-08"]["clones"], 45)
        self.assertEqual(s2["daily"]["2026-12-08"]["views"], 29)
        self.assertEqual(s2["totals"]["clones"], 57)
        self.assertEqual(s2["totals"]["views"], 47)

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            write_outputs(out, s2)
            badge = json.loads((out / "badges" / "clones.json").read_text(encoding="utf-8"))
            self.assertEqual(badge, {"schemaVersion": 1, "label": "Clones", "message": "57", "color": "2563EB"})
            csv_lines = (out / "data" / "history.csv").read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(csv_lines), 3)
            self.assertTrue((out / "README.md").is_file())


def main() -> int:
    parser = argparse.ArgumentParser(description="Collect and archive GitHub repository traffic.")
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", "Vesperlune/Miru"))
    parser.add_argument("--out-dir", default=".")
    parser.add_argument("--use-gh-cli", action="store_true", help="Fetch endpoints via local `gh api` CLI.")
    parser.add_argument("--self-test", action="store_true", help="Run built-in unit tests and exit.")
    args = parser.parse_args()

    if args.self_test:
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(TrafficCollectorTests)
        result = unittest.TextTestRunner(verbosity=2).run(suite)
        return 0 if result.wasSuccessful() else 1

    if args.use_gh_cli:
        fetch = api_get_gh
        fetch_public = api_get_gh
    else:
        traffic_token = os.environ.get("TRAFFIC_TOKEN", "").strip()
        if not traffic_token:
            print(
                "Error: TRAFFIC_TOKEN secret is not set. Create a fine-grained PAT with "
                "'Administration: Read-only' on the repository and add it as secrets.TRAFFIC_TOKEN.",
                file=sys.stderr,
            )
            return 1
        public_token = os.environ.get("GITHUB_TOKEN", "").strip() or traffic_token
        fetch = lambda ep: api_get_rest(ep, traffic_token)
        fetch_public = lambda ep: api_get_rest(ep, public_token)

    repo = args.repo.strip()
    out_dir = Path(args.out_dir)
    existing_path = out_dir / "data" / "traffic.json"
    existing = json.loads(existing_path.read_text(encoding="utf-8")) if existing_path.is_file() else None

    repo_meta = fetch_public(f"repos/{repo}")
    clones_payload = fetch(f"repos/{repo}/traffic/clones")
    views_payload = fetch(f"repos/{repo}/traffic/views")
    referrers_payload = fetch(f"repos/{repo}/traffic/popular/referrers")
    releases_payload = fetch_public(f"repos/{repo}/releases?per_page=100")

    merged = merge_traffic_data(
        existing,
        repo=repo,
        repo_meta=repo_meta,
        clones_payload=clones_payload,
        views_payload=views_payload,
        referrers_payload=referrers_payload,
        releases_payload=releases_payload,
    )
    write_outputs(out_dir, merged)
    totals = merged["totals"]
    print(
        f"Updated traffic-data for {repo}: clones={totals['clones']}, "
        f"views={totals['views']}, downloads={totals['release_downloads']}, "
        f"days={totals['days_tracked']}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
