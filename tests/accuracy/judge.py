"""Compares what personsweep found with the right answers."""

import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

root = Path(sys.argv[1])
truth = json.loads((root / "truth.json").read_text(encoding="utf-8"))
found = defaultdict(Counter)
possible = defaultdict(Counter)
for line in (root / "found.jsonl").read_text(encoding="utf-8").splitlines():
    line = json.loads(line)
    if line["type"] == "finding":
        path = line["path"].split("/sets/")[-1]
        (found if line["certainty"] == "sure" else possible)[path][line["kind"]] += line["values"]
    elif line["type"] == "not_read":
        sys.exit(f"not read: {line}")

wrong = 0
files = ["labelled.log", "prose.txt", "records.jsonl", "named.csv", "unnamed.csv", "dump.sql"]
print("Values that are there and are sure, in percent")
print("| Kind | " + " | ".join(files) + " |")
total, right, other = Counter(), Counter(), 0
for kind in dict.fromkeys(path.split("/")[1] for path in truth["with"]):
    row = []
    for file in files:
        path = f"with/{kind}/{file}"
        there = truth["with"][path][kind]
        got = min(found[path][kind], there)
        total[file] += there
        right[file] += got
        other += sum(count for of, count in found[path].items() if of != kind)
        row.append(f"{100 * got / there:.1f}")
    print(f"| {kind} | " + " | ".join(row) + " |")
print("| all | " + " | ".join(f"{100 * right[file] / total[file]:.1f}" for file in files) + " |")
print(f"Sure, and of another kind than what is there: {other} of {sum(total.values())}")

print("\nNumbers that are of nobody")
count = 0
for path, about in truth["without"].items():
    sure, maybe = sum(found[path].values()), sum(possible[path].values())
    count += about["count"]
    wrong += sure
    print(f"| {about['name']} | {about['count']} | {sure} | {maybe} | {dict(found[path])}")
print(f"Sure among {count} numbers that are of nobody: {wrong}")

if "compared" in truth:
    differences = Counter()
    checked = Counter()
    for path, expected in truth["compared"].items():
        for kind, there in expected.items():
            checked[kind] += 1000
            differences[kind] += found[path][kind] != there
    print("\nFiles of a thousand random numbers with another count than python-stdnum has")
    for kind, number in checked.items():
        print(f"| {kind} | {number} | {differences[kind]} |")
    wrong += sum(differences.values())

lowest = {"labelled.log": 99, "prose.txt": 99, "records.jsonl": 99, "named.csv": 99}
for file, least in lowest.items():
    if 100 * right[file] / total[file] < least:
        print(f"{file} is below {least} percent")
        wrong += 1
sys.exit(1 if wrong else 0)
