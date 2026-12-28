"""Every number of a mail is found, or the mail is named as not read."""
import json
import subprocess
import sys
from pathlib import Path

program, directory = sys.argv[1], Path(sys.argv[2])
truth = json.loads((directory / "truth.json").read_text())


def scan(path):
    run = subprocess.run([program, "scan", "--json", str(path)], capture_output=True, text=True)
    lines = [json.loads(line) for line in run.stdout.splitlines()]
    return run.returncode, lines


code, lines = scan(directory / "eml")
found, named = set(), set()
for line in lines:
    name = Path(line.get("path", "")).name
    if line["type"] == "finding" and line["kind"] == "nl-bsn" and line["certainty"] == "sure":
        found.add(name)
    if line["type"] == "not_read" and line["reason"] == "encoded":
        named.add(name)
failed = 0
for mail in truth:
    name = mail["file"]
    if name in found or name in named:
        continue
    failed += 1
    print("lost in silence:", name, mail["form"], mail["language"])
print(f"{len(truth)} mails, {len(found)} found, {len(named)} named, {failed} lost")
code, lines = scan(directory / "mbox")
values = sum(line["values"] for line in lines if line["type"] == "finding" and line["kind"] == "nl-bsn")
unnamed = [line for line in lines if line["type"] == "not_read" and line["reason"] == "encoded"]
expected = sum(1 for mail in truth if not mail["named"])
print(f"mailbox: {values} numbers for {expected} mails that are read, {len(unnamed)} named, exit {code}")
if values < expected or (any(mail["named"] for mail in truth) and not unnamed):
    failed += 1
sys.exit(1 if failed else 0)
