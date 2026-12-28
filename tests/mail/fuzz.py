"""Mails and mailboxes with small changes, as other programs write them: an empty
line first, a line that says From in the text, no From between mails, odd
boundaries, folded values, a mail inside a mail that says it is text, and more.
Every file has a made up number; it is found, or the file is named."""
import binascii
import importlib.util
import json
import random
import re
import sys
from pathlib import Path

here = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("make", here / "make.py")
make = importlib.util.module_from_spec(spec)
sys.argv = [sys.argv[0]] + sys.argv[1:]
spec.loader.exec_module(make)

out = Path(sys.argv[1])
scale = int(sys.argv[2]) if len(sys.argv) > 2 else 1
seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
draw = random.Random(seed)
make.DRAW = random.Random(seed + 1000)

DATE = b"From sender@example.org Mon Dec 28 10:00:00 2026\n"


def lf(raw):
    return raw.replace(b"\r\n", b"\n")


def empty_first(raw):
    return b"\n" + raw


def from_line(raw):
    head, sep, body = raw.partition(b"\r\n\r\n")
    return head + sep + b"From Monday on we work.\r\n\r\n" + body


def boundary(raw):
    kind = draw.choice([b'boundary = "\\1"', b"boundary=\\1", b'boundary*0="\\1"', b'BOUNDARY="\\1"'])
    return re.sub(rb'boundary="([^"]*)"', kind, raw)


def fold(raw):
    raw = raw.replace(b"Content-Transfer-Encoding: ", b"Content-Transfer-Encoding:\r\n ")
    return raw.replace(b"Content-Type: ", b"Content-Type:\r\n ")


def lower(raw):
    return raw.replace(b"Content-Transfer-Encoding", b"content-transfer-encoding").replace(b"Content-Type", b"CONTENT-TYPE")


def comment(raw):
    return raw.replace(b"Encoding: base64", b"Encoding: base64 (as said)")


def inside(raw):
    kind = draw.choice([b"text/plain", b"application/octet-stream", b"text/x-mail"])
    return b"Content-Type: multipart/mixed; boundary=OUT\r\n\r\n--OUT\r\nContent-Type: " + kind + b"\r\n\r\n" + raw + b"\r\n--OUT--\r\n"


def emlx(raw):
    return str(len(raw)).encode() + b"\n" + raw + b'\n<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n'


def mmdf(raw):
    return b"\x01\x01\x01\x01\n" + raw + b"\x01\x01\x01\x01\n"


def spaces(raw):
    return raw.replace(b"\r\n\r\n", b"\r\n \r\n", 1)


MUTATIONS = [lf, empty_first, from_line, boundary, fold, lower, comment, inside, emlx, mmdf, spaces]


def uuencode(number):
    text = f"naam;bsn\nZork;{number}\n".encode()
    lines = [binascii.b2a_uu(text[at:at + 45]) for at in range(0, len(text), 45)]
    body = b"begin 644 klanten.csv\n" + b"".join(lines) + b"`\nend\n"
    return b"From: a@example.org\r\nContent-Type: text/plain\r\nContent-Transfer-Encoding: x-uuencode\r\n\r\n" + body.replace(b"\n", b"\r\n")


def separators():
    return draw.choice([
        lambda raw: DATE + lf(raw) + b"\n",
        lambda raw: b"From sender@example.org\n" + lf(raw) + b"\n",
        lambda raw: lf(raw) + b"\n",
        lambda raw: b">From x\n" + lf(raw) + b"\n",
        lambda raw: lf(raw) + b"\n\n\n",
    ])


def main():
    (out / "files").mkdir(parents=True)
    (out / "boxes").mkdir()
    truth = []
    base = []
    forms = [form for form in make.FORMS if form not in make.BIG]
    for _ in range(scale):
        for form in forms:
            for language in make.TEXTS:
                number = make.bsn()
                message, named = make.make(form, language, number)
                base.append((message.as_bytes(), named, form))
                if form in ("plain", "header", "qp-equals", "after-quoted", "forwarded") and language != "en":
                    break
        number = make.bsn()
        base.append((uuencode(number), True, "uuencode"))
    # Other forms of the reports: wrapped LDIF, data addresses, hard spaces, escapes.
    extra = []
    for _ in range(scale * 4):
        number = make.bsn()
        grouped = number[:3] + "\xa0" + number[3:6] + "\xa0" + number[6:]
        encoded = __import__("base64").b64encode(f"naam;bsn\nZork;{number}\n".encode()).decode()
        extra += [
            (f"BSN: {grouped}\n".encode("latin1"), False, "latin1-space"),
            (("Content-Type: text/plain; charset=iso-8859-1\nContent-Transfer-Encoding: quoted-printable\n\nBSN: " + grouped.replace("\xa0", "=A0") + "\n").encode(), False, "qp-space"),
            (("dn: cn=Zork,dc=example,dc=org\ndescription:: " + encoded[:60] + "\n " + encoded[60:] + "\n").encode(), True, "ldif-wrapped"),
            (('{"a":"data:text/csv;base64,' + encoded + '","b":"x"}\n').encode(), True, "data-address"),
            (('{"bsn":"' + "".join(f"\\u00{ord(c):02x}" for c in number) + '"}\n').encode(), False, "json-escape"),
            (f"id;file\n1;\"data:text/csv;base64,{encoded}\"\n".encode(), True, "data-cell"),
        ]
    base += extra
    count = 0
    for raw, named, form in base:
        steps = [[mutation] for mutation in MUTATIONS] + [draw.sample(MUTATIONS, draw.randint(2, 3))]
        for chain in steps:
            changed = raw
            for mutation in chain:
                changed = mutation(changed)
            name = f"{count:05d}.eml"
            (out / "files" / name).write_bytes(changed)
            truth.append({"file": "files/" + name, "named": named, "form": form, "changes": [m.__name__ for m in chain], "mails": 1})
            count += 1
    for number in range(max(10, len(base) // 4)):
        picked = [draw.choice(base) for _ in range(draw.randint(2, 6))]
        glue = separators()
        data = b"".join(glue(raw) for raw, _, _ in picked)
        name = f"box{number:04d}.mbox"
        (out / "boxes" / name).write_bytes(data)
        truth.append({"file": "boxes/" + name, "named": any(named for _, named, _ in picked), "form": "mailbox", "changes": [], "mails": len(picked)})
    (out / "truth.json").write_text(json.dumps(truth))
    print(len(truth), "files")


main()
