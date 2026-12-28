"""Runs programs over the files of fuzz.py. A made up number has to be found, or its
file named. With older programs after the first: no file that an older one found or
named may be silent now. Usage: compare.py DIRECTORY NEW [OLD...]"""
import json
import subprocess
import sys
from pathlib import Path

directory = Path(sys.argv[1])
programs = sys.argv[2:]
truth = {entry["file"]: entry for entry in json.loads((directory / "truth.json").read_text())}


def status(program):
    found, named = set(), set()
    for part in ("files", "boxes"):
        run = subprocess.run([program, "scan", "--json", str(directory / part)], capture_output=True, text=True, timeout=1800)
        for line in map(json.loads, run.stdout.splitlines()):
            if "path" not in line:
                continue
            name = part + "/" + Path(line["path"].split("!/")[0]).name
            if line["type"] == "finding" and line["kind"] == "nl-bsn" and line["certainty"] == "sure":
                found.add(name)
            elif line["type"] == "not_read":
                named.add(name)
    return found, named


results = [status(program) for program in programs]
found, named = results[0]
failed = 0
for name, entry in sorted(truth.items()):
    if name not in found and name not in named:
        failed += 1
        if failed <= 30:
            print("lost without a word:", name, entry["form"], entry["changes"])
print(f"{len(truth)} files, {len(found)} with a number found, {len(named)} named, {failed} lost without a word")
for program, (old_found, old_named) in zip(programs[1:], results[1:]):
    silent = [name for name in truth if (name in old_found or name in old_named) and name not in found and name not in named]
    print(f"{program}: found {len(old_found)}, named {len(old_named)}, silent now where it was not: {len(silent)}")
    for name in silent[:20]:
        print("  ", name, truth[name]["form"], truth[name]["changes"])
    failed += len(silent)
sys.exit(1 if failed else 0)
