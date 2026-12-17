"""Prepare a local, candidate-specific review of native Windows theme captures.

Run after capture-service-review.ps1 with Python 3.12 and Pillow:
  python scripts/inspect-service-review.py --sha FULL_SHA256 --out nt12-inspection-first MANIFEST [RERUN ...]

Use raw target/review-*.csv manifests in oldest-to-newest order. Review the sheets,
full-size PNGs and traces, then fill decisions.csv. Leave theme_id empty for a group
decision, or provide an ID for a cell override. Copy the selected tour from groups.csv
or the evidence path. Omit the tour only when the group has no usable images.
Rerun with a fresh --out and --decisions target/nt12-inspection-first/decisions.csv.
Statuses are pass, fail, blocked and skipped. Record an actual observation for each
decision and a reason for failures or gaps. This tool never assigns a pass itself.
"""

import argparse
import csv
from dataclasses import dataclass, field
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP
from pathlib import Path
import re
import stat

from PIL import Image, ImageDraw, ImageFont


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
KEY = ("service", "theme_id", "appearance", "viewport", "route")
GROUP = ("service", "appearance", "viewport", "route")
DECISIONS = (*KEY, "tour", "status", "actual", "reason")
MANIFEST = re.compile(r"review-([0-9a-f]{12})-[0-9a-f]{32}\.csv", re.IGNORECASE)
OUT_DIR = re.compile(r"nt12-inspection-[a-z0-9-]+")
TOUR = re.compile(r"tour-(yt|sp)-(light|dark)-[0-9a-f]{32}")
FRAME = re.compile(r"theme_(\d{2})_([a-z0-9-]+)\.png")
LOOK = re.compile(r"tour appearance (yt|ytm|sp) ([a-z0-9-]+) scale=([\d.]+) reduced=(true|false)")
SHOT = re.compile(r"tour screenshot saved: ([a-z0-9-]+)")
MAX_TRACE_BYTES = 16 * 1024 * 1024


@dataclass
class Attempt:
    manifest: str
    group: tuple
    result: str = "rejected"
    build: str = ""
    tour: str = ""
    flags: list = field(default_factory=list)
    frames: dict = field(default_factory=dict)


def values(row, fields):
    return tuple(row[name] for name in fields)


def existing(path, kind):
    if path.is_symlink():
        raise ValueError(f"Linked {kind} is ineligible.")
    try:
        info = path.lstat()
    except OSError as exc:
        raise ValueError(f"Missing {kind}.") from exc
    if getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
        raise ValueError(f"Reparse point for {kind} is ineligible.")
    valid = stat.S_ISDIR(info.st_mode) if kind == "directory" else stat.S_ISREG(info.st_mode)
    if not valid:
        raise ValueError(f"Invalid {kind}.")
    return info


def local_path(value):
    path = Path(value)
    if not value or ".." in path.parts or (path.anchor and not path.is_absolute()):
        raise ValueError("Expected a path under the checkout's target directory.")
    return path if path.is_absolute() else ROOT / path


def read_csv(path, fields=None):
    with path.open(encoding="utf-8-sig", newline="") as table:
        reader = csv.DictReader(table)
        if not reader.fieldnames or (fields is not None and reader.fieldnames != list(fields)):
            raise ValueError(f"Unexpected columns in {path.name}.")
        rows = list(reader)
        if any(None in row or None in row.values() for row in rows):
            raise ValueError(f"Malformed row in {path.name}.")
        return reader.fieldnames, rows


def write_csv(path, fields, rows):
    with path.open("x", encoding="utf-8-sig", newline="") as table:
        writer = csv.DictWriter(table, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)


def matrix_rows(path, raw_rows):
    keyed = {values(row, KEY): row for row in raw_rows}
    if len(raw_rows) != 324 or len(keyed) != 324:
        raise ValueError(f"Expected 324 unique keys in {path.name}.")
    return keyed


def manifest_rows(value, sha, columns, template):
    path = local_path(value)
    match = MANIFEST.fullmatch(path.name)
    if path.parent != TARGET or not match or match[1].upper() != sha[:12]:
        raise ValueError("Expected a raw review manifest under target with the candidate hash prefix.")
    existing(path, "manifest")
    _, raw_rows = read_csv(path, columns)
    rows = matrix_rows(path, raw_rows)
    if rows.keys() != template.keys():
        raise ValueError(f"Unexpected matrix keys in {path.name}.")
    for key, row in rows.items():
        if any(row[name] != template[key][name] for name in ("input", "expected")):
            raise ValueError(f"Changed template expectations in {path.name}.")
        if row["status"] not in {"unrun", "fail"} or row["actual"]:
            raise ValueError(f"Expected an unreviewed capture manifest in {path.name}.")
        if row["build"] and row["build"].upper() != sha:
            raise ValueError(f"Candidate SHA mismatch in {path.name}.")
    return path, rows


def failure_reason(rows):
    reason = rows[0]["reason"]
    for fragment, label in (
        ("Tour timed out", "Capture timed out"),
        ("Missed a control", "Capture missed a control"),
        ("Replies did not open", "Replies did not open"),
        ("Expected one playing Music track", "Music did not start before switching"),
        ("Quality menu round trip failed", "Quality submenu did not reopen"),
        ("Candidate changed", "Candidate changed during capture"),
    ):
        if fragment in reason:
            return label
    return "Capture script reported failure"


def frame_info(row, sha, scale):
    if row["build"].upper() != sha:
        raise ValueError("Frame is missing the exact candidate hash.")
    if row["scale"] != str(scale) or row["data_source"] != "live signed-out":
        raise ValueError("Unexpected frame scale or data source.")
    path = local_path(row["evidence_path"])
    tour = TOUR.fullmatch(path.parent.name)
    frame = FRAME.fullmatch(path.name)
    if (path.parent.parent != TARGET or not tour or tour.groups() != values(row, GROUP)[:2]
            or not frame or frame[2] != row["theme_id"]):
        raise ValueError("Frame path does not match the expected disposable tour and theme.")
    existing(path.parent, "directory")
    existing(path, "PNG")
    size = tuple(int((Decimal(value) * scale).quantize(Decimal(1), rounding=ROUND_HALF_UP))
                 for value in row["viewport"].split("x"))
    try:
        with Image.open(path) as image:
            if image.format != "PNG" or image.size != size:
                raise ValueError("Unexpected PNG dimensions or format.")
            image.load()
    except (OSError, Image.DecompressionBombError) as exc:
        raise ValueError("Frame could not be decoded.") from exc
    return int(frame[1]), path


def route_flags(trace, route):
    flags = []
    if "tour target unavailable" in trace:
        flags.append("named input target unavailable")
    if re.search(r"panicked at|tour screenshot failed|mpv HD load failed|tour fixture ", trace):
        flags.append("panic, capture failure, HD fallback or fixture marker in live tour")
    if route == "comments" and "YouTube replies toggled, opening=true" not in trace:
        flags.append("no expanded replies marker")
    if route == "watch-gear":
        transitions = re.findall(r"tour player menu (\d+ -> \d+)", trace)
        if transitions != ["0 -> 2", "2 -> 0", "0 -> 2"]:
            flags.append("required Quality, Back, Quality sequence absent")
        if not re.search(r"YouTube player Toggle at [1-9]\d*\.\d+", trace):
            flags.append("no Watch pause above one second")
    if route == "shorts":
        loads = re.split(r"mpv HD ([A-Za-z0-9_-]{11}): \d+x\d+", trace)
        ready = {video for video, events in zip(loads[1::2], loads[2::2])
                 if re.search(r"YouTube playback ready after|mpv playback \d+x\d+", events)}
        if len(ready) < 2:
            flags.append("fewer than two distinct Shorts with HD decoder evidence")
    if route == "music-dock":
        audio = re.findall(r"audio: (start generation|pause at|resume)", trace)
        switches = re.findall(r"service switch to ([A-Za-z ]+) \(generation", trace)
        if audio != ["start generation"] or switches != ["Spotify"] or not re.search(
                r"audio: start generation[\s\S]*?service switch to Spotify \(generation", trace):
            flags.append("expected one uninterrupted Music generation before one Spotify switch")
    return flags


def trace_flags(trace, service, route, rows, scale):
    flags = route_flags(trace, route)
    looks = []
    saved = []
    for line in trace.splitlines():
        look = LOOK.search(line)
        if look:
            looks.append(look.groups())
        shot = SHOT.search(line)
        if shot:
            saved.append((shot[1], looks[-1] if looks else None))
    expected = [(theme, (service, theme, scale, "false")) for theme, _ in rows]
    actual = [(theme, (view[0], view[1], Decimal(view[2]), view[3]) if view else None)
              for theme, view in saved]
    if actual != expected:
        flags.append("saved frames do not follow the expected service, theme and scale sequence")
    return flags


def inspect_attempt(manifest, group, rows, sha, scale):
    attempt = Attempt(manifest, group)
    if any(row["status"] == "fail" for row in rows):
        attempt.result = "capture-failed"
        attempt.flags = [failure_reason([row for row in rows if row["status"] == "fail"])]
        return attempt
    try:
        ordered = sorted((frame_info(row, sha, scale), row["theme_id"]) for row in rows)
        tours = {path.parent for (_, path), _ in ordered}
        if len(tours) != 1 or [index for (index, _), _ in ordered] != list(range(len(rows))):
            raise ValueError("Frames do not come from one complete tour.")
        tour = tours.pop()
        trace_file = tour / "trace.log"
        if existing(trace_file, "trace log").st_size > MAX_TRACE_BYTES:
            raise ValueError("Trace is too large for inspection.")
        trace = trace_file.read_text(encoding="utf-8-sig", errors="replace")
        frames = [(theme, path) for (_, path), theme in ordered]
        attempt.flags = trace_flags(trace, group[0], group[3], frames, scale)
        attempt.result = "trace-flagged" if attempt.flags else "captured"
        attempt.build = sha
        attempt.tour = tour.name
        attempt.frames = dict(frames)
    except (ValueError, InvalidOperation) as exc:
        attempt.flags = [str(exc) or "Invalid frame metadata"]
    except OSError:
        attempt.flags = ["Evidence could not be read"]
    return attempt


def read_decisions(value, template, selected):
    if not value:
        return []
    path = local_path(value)
    if (path.parent.parent != TARGET or not OUT_DIR.fullmatch(path.parent.name)
            or path.name != "decisions.csv"):
        raise ValueError("Decisions must come from a prior inspection directory under target.")
    existing(path.parent, "directory")
    existing(path, "decision file")
    _, decisions = read_csv(path, DECISIONS)
    seen = set()
    for row in decisions:
        key = values(row, KEY)
        group = values(row, GROUP)
        if key in seen or group not in selected or (row["theme_id"] and key not in template):
            raise ValueError("Unknown or duplicate decision key.")
        seen.add(key)
        status = row["status"]
        if (status not in {"pass", "fail", "blocked", "skipped"} or not row["actual"].strip()
                or (status != "pass" and not row["reason"].strip())):
            raise ValueError("A decision requires a status, an observation and a reason for any gap.")
        attempt = selected[group]
        if row["tour"] != (attempt.tour if attempt else ""):
            raise ValueError("A decision refers to a tour other than the selected evidence.")
        if status == "pass" and (not attempt or attempt.result != "captured"):
            raise ValueError("A pass decision requires a complete capture with no trace flags.")
    return sorted(decisions, key=lambda row: bool(row["theme_id"]))


def relative(path):
    return path.relative_to(ROOT).as_posix()


def contact_sheet(path, attempt, review):
    colors = ("#10151c", "#e8eef5", "#b4c1d2")
    board = Image.new("RGB", (1392, 784), colors[0])
    draw = ImageDraw.Draw(board)
    heading = ImageFont.load_default(size=23)
    label = ImageFont.load_default(size=16)
    draw.text((14, 10), "  /  ".join(attempt.group), font=heading, fill=colors[1])
    draw.text((14, 41), f"{attempt.tour}  |  {attempt.result}", font=label, fill=colors[2])
    for index, (theme, frame) in enumerate(attempt.frames.items()):
        x = 14 + 460 * (index % 3)
        y = 68 + 352 * (index // 3)
        status = review[theme]["status"]
        draw.text((x, y), f"{theme}  /  {status}", font=label, fill=colors[1])
        with Image.open(frame) as image:
            image.thumbnail((448, 322), Image.Resampling.LANCZOS)
            board.paste(image, (x, y + 22))
    board.save(path)


def run(args):
    existing(TARGET, "directory")
    sha = args.sha.upper()
    if not re.fullmatch(r"[A-F0-9]{64}", sha) or not OUT_DIR.fullmatch(args.out):
        raise ValueError("Supply a full SHA-256 and a fresh nt12-inspection-* output directory name.")
    scale = Decimal(args.scale).normalize()
    if not scale.is_finite() or not Decimal("0.5") <= scale <= 4:
        raise ValueError("Supply a display scale between 0.5 and 4.")
    output = TARGET / args.out
    if output.exists() or output.is_symlink():
        raise ValueError("Output directory already exists. Choose a new name.")
    template_path = ROOT / "tasks" / "theme-review.csv"
    columns, blanks = read_csv(template_path)
    template = matrix_rows(template_path, blanks)
    reviews = {key: dict(row, build=sha) for key, row in template.items()}
    groups = {}
    for key, row in template.items():
        groups.setdefault(values(row, GROUP), []).append(key)
    if (len(groups) != 72 or sorted(map(len, groups.values())) != [4] * 36 + [5] * 36
            or sum(key[0] == "yt" for key in template) != 180 or any(
                row["status"] != "unrun" for row in blanks)):
        raise ValueError("Template is not the blank 180 YouTube and 144 Spotify matrix.")

    attempts = {group: [] for group in groups}
    manifests = set()
    for value in args.manifest:
        manifest, rows = manifest_rows(value, sha, columns, template)
        if manifest in manifests:
            raise ValueError("The same manifest was supplied twice.")
        manifests.add(manifest)
        for group, keys in groups.items():
            batch = [rows[key] for key in keys]
            if any(row["evidence_path"] or row["build"] or row["status"] == "fail" for row in batch):
                attempts[group].append(inspect_attempt(relative(manifest), group, batch, sha, scale))

    selected = {}
    for group, candidates in attempts.items():
        selected[group] = next((item for item in reversed(candidates) if item.result == "captured"),
                               next((item for item in reversed(candidates) if item.frames), None))
        attempt = selected[group]
        for key in groups[group]:
            if not attempt:
                reviews[key]["reason"] = "No usable capture. See attempts.csv." if candidates else "Capture not run."
                continue
            reviews[key].update(scale=str(scale), data_source="live signed-out",
                                evidence_path=relative(attempt.frames[key[1]]),
                                reason="; ".join(attempt.flags) or "Awaiting manual inspection.")

    decisions = read_decisions(args.decisions, template, selected)
    for row in decisions:
        keys = [values(row, KEY)] if row["theme_id"] else groups[values(row, GROUP)]
        for key in keys:
            reviews[key].update({field: row[field] for field in ("status", "actual", "reason")})

    output.mkdir()
    sheets = output / "contact-sheets"
    sheets.mkdir()
    group_rows = []
    attempt_rows = []
    for group, keys in groups.items():
        attempt = selected[group]
        header = dict(zip(GROUP, group))
        sheet = ""
        if attempt:
            path = sheets / ("-".join(group) + ".png")
            contact_sheet(path, attempt, {key[1]: reviews[key] for key in keys})
            sheet = path.relative_to(output).as_posix()
        group_rows.append(dict(header, tour=attempt.tour if attempt else "", contact_sheet=sheet,
                               flags="; ".join(attempt.flags) if attempt else ""))
        for item in attempts[group]:
            attempt_rows.append(dict(header, manifest=item.manifest, build=item.build, tour=item.tour,
                                     result=item.result, selected=item is attempt, flags="; ".join(item.flags)))
    write_csv(output / "review.csv", columns, reviews.values())
    write_csv(output / "groups.csv", (*GROUP, "tour", "contact_sheet", "flags"), group_rows)
    write_csv(output / "attempts.csv", (*GROUP, "manifest", "build", "tour", "result", "selected", "flags"), attempt_rows)
    write_csv(output / "decisions.csv", DECISIONS, decisions)
    captures = sum(row["evidence_path"] != "" for row in reviews.values())
    counts = {status: sum(row["status"] == status for row in reviews.values())
              for status in ("unrun", "pass", "fail", "blocked", "skipped")}
    print(f"{relative(output)}: {captures} cell captures, {len(attempt_rows)} group attempts, {counts}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--sha", required=True, help="Expected full hexadecimal SHA-256 of the exact candidate")
    parser.add_argument("--out", required=True, help="Fresh nt12-inspection-* directory name under target")
    parser.add_argument("--scale", default="1.25", help="Expected display scale, default 1.25")
    parser.add_argument("--decisions", help="Manually completed decisions.csv from a previous inspection")
    parser.add_argument("manifest", nargs="+", help="Raw manifest paths, oldest to newest")
    try:
        run(parser.parse_args())
    except (ValueError, InvalidOperation) as exc:
        parser.error(str(exc) or "Invalid decimal scale")
    except OSError as exc:
        parser.error(f"Could not read or write review evidence ({exc.strerror}).")


if __name__ == "__main__":
    main()
