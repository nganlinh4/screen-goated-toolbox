"""Make a local report with raw evidence links. Video stays beside the report."""
import argparse
from html import escape
import re
import shutil
import subprocess
from urllib.parse import quote

from sgt_runs import evidence, manifest, read, run_dir


def table(headings, rows):
    header = "".join(f"<th>{escape(key)}</th>" for key in headings)
    body = "".join("<tr>" + "".join(f"<td>{escape(str(v))}</td>" for v in row) + "</tr>" for row in rows)
    return f"<div><table><thead><tr>{header}</tr></thead><tbody>{body}</tbody></table></div>"


def resources(trace):
    names = {"private": "Private bytes", "rss": "Summed RSS (bytes)", "threads": "Threads",
             "handles": "Handles", "processes": "Processes", "observerMs": "Sampling time (ms)"}
    observations = trace["rows"]
    rows = []
    for field, peak in trace["peaks"].items():
        first, last = observations[0][field], observations[-1][field]
        rows.append((names.get(field, field), f"{first:,}", f"{peak:,}", f"{last:,}"))
    result = table(["Process tree", "First", "Sampled peak", "Last"], rows)
    if observations and "rootPeakCommit" in observations[-1]:
        last = observations[-1]
        result += (f'<p>Windows recorded a peak commit of {last["rootPeakCommit"]:,} bytes and '
                   f'a peak working set of {last["rootPeakWorkingSet"]:,} bytes for the main process. '
                   'These include time before sampling and exclude child processes.</p>')
    return result


def cues(path):
    if not shutil.which("ffmpeg"):
        return []
    proc = subprocess.run(
        ["ffmpeg", "-nostdin", "-nostats", "-hide_banner", "-protocol_whitelist", "file",
         "-f", "matroska", "-i", str(path), "-t", "120", "-an", "-vf",
         "freezedetect=n=-45dB:d=0.4", "-f", "null", "-"],
        capture_output=True, text=True, errors="replace", timeout=90, check=True)
    return re.findall(r"lavfi.freezedetect.freeze_(start|end): ([0-9.]+)", proc.stderr)[:32]


def render(folder, notes):
    run = manifest(folder)
    sections = []
    if (folder / "size.json").exists():
        data = read(evidence(folder, "size.json"))
        if data["candidate"] != run:
            raise ValueError("Wrong size comparison")
        rows = [(r["metric"], f"{r['baseline']:,}", f"{r['candidate']:,}", f"{r['delta']:+,}",
                 f"{r['limit']:,}" if r["limit"] is not None else "—", r["status"])
                for r in data["comparisons"]]
        sections.append("<h2>Artifact size in bytes</h2>" + table(
            ["Measure", "Before", "After", "Change", "Limit", "Signal"], rows)
            + '<p>Parts can overlap. Expanded entries exclude installation overhead. '
              '<a href="size.json">Both artifacts</a></p>')
    if (folder / "comparison.json").exists():
        data = read(evidence(folder, "comparison.json"))
        if data["candidate"]["run"] != run["run"]:
            raise ValueError("Wrong comparison")
        if "sizeNote" in data and not (folder / "size.json").exists():
            sections.append(f'<p>{escape(data["sizeNote"])}</p>')
        rows = [(r["case"], r["metric"], r["unit"], r["baseline"], r["candidate"],
                 f"{r['changePct']:+g}%" if r["changePct"] is not None else "—",
                 f"{r['wins']}/{r['pairs']}", r["verdict"]) for r in data["comparisons"]]
        sections.append("<h2>Paired measurements</h2>" + table(
            ["Case", "Metric", "Unit", "Before", "After", "Change", "Wins", "Signal"], rows)
            + '<p>Values are medians. Check the ranges, result checks and budgets before accepting a change. '
              '<a href="comparison.json">All observations</a></p>')
    if (folder / "resources.json").exists():
        trace = read(evidence(folder, "resources.json"))
        if trace["run"] != run["run"]:
            raise ValueError("Wrong resource trace")
        sections.append("<h2>Resource use</h2>" + resources(trace)
                        + "".join(f"<p>{escape(issue)}</p>" for issue in trace["issues"])
                        + f'<p>{len(trace["rows"])} samples · {escape(trace["reason"])} · '
                          '<a href="resources.json">Time series</a></p>')
    if (folder / "settings.json").exists():
        cycle = read(evidence(folder, "settings.json"))
        if cycle["run"] != run["run"] or not cycle["frames"]:
            raise ValueError("Wrong or empty settings cycle")
        frames = []
        for frame in cycle["frames"]:
            link = quote(evidence(folder, frame["image"]).name)
            width, height = frame["clientPixels"][2:]
            label = escape(f"{frame['action']} · {width} × {height}")
            frames.append(f'<a href="{link}"><img loading="lazy" src="{link}" alt="{label}">{label}</a>')
        sections.append('<h2>Settings recovery</h2><a href="settings.json">Window measurements</a>'
                        + '<div class="frames">' + "".join(frames) + '</div>')
    for video in sorted((folder / "video").glob("*/video.webm")):
        if video.resolve(strict=True) != video:
            raise ValueError("Redirected recording")
        link = quote(video.relative_to(folder).as_posix())
        points = " ".join(f'<button data-at="{t}">{kind} {t}s</button>' for kind, t in cues(video))
        sections.append(f'<section><h2>{escape(video.parent.name)}</h2>'
                        f'<video controls muted preload="metadata" src="{link}"></video>'
                        f'<p>Review quiet intervals in the first two minutes alongside the actions in '
                        f'<a href="{link.removesuffix("video.webm")}trace.zip">the Playwright trace</a>. A still image alone '
                        f'does not establish a stall.</p>{points}</section>')
    if not sections:
        raise ValueError("No comparison, resource trace or capture found")
    return f"""<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>SGT performance review</title>
<style>
body{{margin:auto;max-width:1000px;padding:4vw;background:#12151b;color:#ecf1f7;font:16px/1.5 system-ui}}
small,a{{color:#91dace}} h1{{font-size:2rem;margin:.25em 0}} h2{{margin:2em 0 .75em;font-size:1.2rem}}
div{{overflow:auto}}table{{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}}
th,td{{text-align:left;padding:.65em;border-bottom:1px solid #455062}}th,p{{color:#b6c3d3}}
video{{width:100%}}button{{cursor:pointer;border:0;background:#253d47;color:white;padding:.65em;margin:.2em}}
.frames{{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,265px),1fr));gap:1em;margin:1em 0}}
.frames img{{display:block;width:100%;margin-bottom:.5em}}
body{{overflow-wrap:anywhere}}</style>
<small>SCREEN GOATED TOOLBOX &nbsp; / &nbsp; {escape(run['started'])}</small>
<h1>{escape(run['flow'])}</h1><p>{escape(run['profile'])} · {escape(run['revision'][:12])}
 · SHA-256 {escape(run['sha256'][:16])}…{f" · {run['artifactBytes']:,} bytes" if 'artifactBytes' in run else ''} · <a href="run.json">Identity</a></p>
<ul>{''.join('<li>'+escape(note)+'</li>' for note in notes)}</ul>{''.join(sections)}
<script>document.querySelectorAll('button[data-at]').forEach(b=>b.onclick=()=>{{
const v=b.closest('section').querySelector('video');v.pause();v.currentTime=+b.dataset.at;}});</script></html>"""


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=run_dir)
    parser.add_argument("--note", action="append", default=[])
    args = parser.parse_args()
    html = render(args.run, args.note)
    target = args.run / "report.html"
    with target.open("x", encoding="utf-8") as stream:
        stream.write(html)
    print(target)
